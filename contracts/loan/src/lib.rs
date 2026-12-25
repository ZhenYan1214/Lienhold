#![no_std]
//! Example lender app: a fixed-term loan between two parties, secured by a pledge.
//! It never holds the collateral. On default the lender gets shares worth the debt
//! plus a fixed penalty, and every other share is unlocked for the borrower.
//!
//! There is no admin. Price feeds and limits are fixed at deployment.
use interfaces::{EnforcerClient, RegistryClient};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, xdr::ToXdr, Address, BytesN, Env, Vec,
};

mod price;
#[cfg(test)]
mod test;
pub use price::{Feed, Quote};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum LoanError {
    NotFound = 1,
    InvalidTerms = 2,
    NotDue = 3,
    AlreadyAccepted = 4,
    NotAccepted = 5,
    UnsupportedToken = 6,
    NoFreshPrice = 7,
    NotEnoughCollateral = 8,
    InvalidConfig = 9,
}

#[contracttype]
#[derive(Clone)]
pub struct Config {
    /// Highest debt allowed at the start, as a share of the collateral's value.
    pub max_ltv_bps: u32,
    /// Extra the lender gets on default, for the cost of redeeming the shares.
    pub penalty_bps: u32,
    /// If no fresh price exists this long after the due date, the price recorded when
    /// the loan started is used, so a dead oracle cannot lock both sides forever.
    pub price_grace: u64,
}

#[contracttype]
#[derive(Clone)]
pub struct Terms {
    pub lender: Address,
    pub borrower: Address,
    pub cash: Address,
    pub principal: i128,
    pub repay_amount: i128,
    pub collateral: Address,
    pub collateral_amount: i128,
    pub due: u64,
}

#[contracttype]
#[derive(Clone)]
pub struct Active {
    pub lien_id: BytesN<32>,
    /// What is still owed. Falls below `repay_amount` only after a partial claim.
    pub debt: i128,
    pub start_quote: Quote,
}

#[contracttype]
#[derive(Clone)]
pub struct Loan {
    pub terms: Terms,
    /// Empty while the offer waits for the borrower.
    pub active: Vec<Active>,
}

#[contracttype]
#[derive(Clone)]
pub struct Owed {
    pub lender: Address,
    pub cash: Address,
    pub amount: i128,
}

#[contractevent]
pub struct Defaulted {
    #[topic]
    pub loan_id: BytesN<32>,
    pub shares_to_lender: i128,
    pub shares_unlocked: i128,
    pub debt_left: i128,
}

#[contracttype]
enum Key {
    Registry,
    Enforcer,
    Config,
    /// Offers made so far by a lender. Not shared, so lenders never block each other.
    Count(Address),
    Feed(Address),
    Loan(BytesN<32>),
    Owed(BytesN<32>),
}

const TTL: u32 = 90 * 17_280;

#[contract]
pub struct LoanContract;

#[contractimpl]
impl LoanContract {
    pub fn __constructor(
        e: &Env,
        registry: Address,
        enforcer: Address,
        config: Config,
        feeds: Vec<Feed>,
    ) {
        if config.max_ltv_bps == 0 || config.max_ltv_bps > 10_000 || config.penalty_bps > 1_000 {
            panic_with_error!(e, LoanError::InvalidConfig);
        }
        let s = e.storage().instance();
        s.set(&Key::Registry, &registry);
        s.set(&Key::Enforcer, &enforcer);
        s.set(&Key::Config, &config);
        for feed in feeds.iter() {
            s.set(&Key::Feed(feed.token.clone()), &feed);
        }
    }

    /// The lender posts terms for one borrower and puts the cash in this contract.
    pub fn offer(e: &Env, terms: Terms) -> BytesN<32> {
        terms.lender.require_auth();
        if terms.principal <= 0
            || terms.repay_amount < terms.principal
            || terms.collateral_amount <= 0
            || terms.lender == terms.borrower
            || terms.cash == terms.collateral
            || terms.due <= e.ledger().timestamp()
        {
            panic_with_error!(e, LoanError::InvalidTerms);
        }
        feed(e, &terms.cash);
        feed(e, &terms.collateral);
        let count_key = Key::Count(terms.lender.clone());
        let count: u32 = e.storage().persistent().get(&count_key).unwrap_or(0);
        put(e, &count_key, &(count + 1));
        let id: BytesN<32> = e.crypto().sha256(&(terms.lender.clone(), count).to_xdr(e)).into();
        e.storage().instance().extend_ttl(TTL - 17_280, TTL);
        TokenClient::new(e, &terms.cash).transfer(
            &terms.lender,
            &e.current_contract_address(),
            &terms.principal,
        );
        put(e, &Key::Loan(id.clone()), &Loan { terms, active: Vec::new(e) });
        id
    }

    /// Takes the cash back if the borrower has not accepted.
    pub fn cancel(e: &Env, id: BytesN<32>) {
        let t = take_offer(e, id.clone());
        t.lender.require_auth();
        let me = e.current_contract_address();
        TokenClient::new(e, &t.cash).transfer(&me, &t.lender, &t.principal);
    }

    /// The borrower accepts. Pledge and cash happen together or not at all. Needs a
    /// fresh price, and enough collateral at that price.
    pub fn accept(e: &Env, id: BytesN<32>) {
        let t = take_offer(e, id.clone());
        t.borrower.require_auth();
        if t.due <= e.ledger().timestamp() {
            panic_with_error!(e, LoanError::InvalidTerms);
        }
        let start_quote =
            quote(e, &t).unwrap_or_else(|| panic_with_error!(e, LoanError::NoFreshPrice));
        if !start_quote.covers(e, t.collateral_amount, t.repay_amount, config(e).max_ltv_bps) {
            panic_with_error!(e, LoanError::NotEnoughCollateral);
        }
        let me = e.current_contract_address();
        // The pledge is on record for the lender. This contract is only its agent.
        let lien_id = registry(e).pledge(
            &t.borrower,
            &t.collateral,
            &t.lender,
            &me,
            &t.collateral_amount,
            &t.due,
        );
        TokenClient::new(e, &t.cash).transfer(&me, &t.borrower, &t.principal);
        let active = Vec::from_array(e, [Active { lien_id, debt: t.repay_amount, start_quote }]);
        put(e, &Key::Loan(id), &Loan { terms: t, active });
    }

    /// Pays the debt and unlocks the pledge, until the lender has claimed. The cash goes
    /// through this contract, so a lender who cannot or will not receive it cannot
    /// block the repayment; it then waits for `withdraw`.
    pub fn repay(e: &Env, id: BytesN<32>) {
        let (t, a) = take_active(e, id.clone());
        t.borrower.require_auth();
        let cash = TokenClient::new(e, &t.cash);
        let me = e.current_contract_address();
        cash.transfer(&t.borrower, &me, &a.debt);
        unlock_rest(e, a.lien_id);
        if !matches!(cash.try_transfer(&me, &t.lender, &a.debt), Ok(Ok(()))) {
            put(e, &Key::Owed(id), &Owed { lender: t.lender, cash: t.cash, amount: a.debt });
        }
    }

    /// Sends a repayment that could not be delivered. Anyone may call; only the lender
    /// is paid.
    pub fn withdraw(e: &Env, id: BytesN<32>) {
        let key = Key::Owed(id);
        let owed: Owed = e
            .storage()
            .persistent()
            .get(&key)
            .unwrap_or_else(|| panic_with_error!(e, LoanError::NotFound));
        e.storage().persistent().remove(&key);
        let me = e.current_contract_address();
        TokenClient::new(e, &owed.cash).transfer(&me, &owed.lender, &owed.amount);
    }

    /// After the due date: the lender takes shares worth the debt plus the penalty, and
    /// the rest is unlocked. If the issuer froze part of the wallet and the payout falls
    /// short, the loan stays open for the unpaid part. Returns the shares paid.
    pub fn claim_default(e: &Env, id: BytesN<32>) -> i128 {
        let (t, a) = take_active(e, id.clone());
        t.lender.require_auth();
        let now = e.ledger().timestamp();
        if now <= t.due {
            panic_with_error!(e, LoanError::NotDue);
        }
        let cfg = config(e);
        let q = match quote(e, &t) {
            Some(q) => q,
            None if now > t.due.saturating_add(cfg.price_grace) => a.start_quote.clone(),
            None => panic_with_error!(e, LoanError::NoFreshPrice),
        };
        let lien = registry(e).get_lien(&a.lien_id).unwrap();
        let full = q.shares_for(e, a.debt, cfg.penalty_bps);
        let target = full.min(lien.amount);
        let enforcer: Address = e.storage().instance().get(&Key::Enforcer).unwrap();
        let paid = EnforcerClient::new(e, &enforcer).enforce(&a.lien_id, &t.lender, &target);

        let (unlocked, debt_left) = if paid < target {
            let left = price::unpaid(e, a.debt, paid, full);
            let active = Vec::from_array(e, [Active { debt: left, ..a }]);
            put(e, &Key::Loan(id.clone()), &Loan { terms: t, active });
            (0, left)
        } else {
            (unlock_rest(e, a.lien_id), 0)
        };
        Defaulted { loan_id: id, shares_to_lender: paid, shares_unlocked: unlocked, debt_left }
            .publish(e);
        paid
    }

    pub fn get_loan(e: &Env, id: BytesN<32>) -> Option<Loan> {
        e.storage().persistent().get(&Key::Loan(id))
    }

    pub fn get_owed(e: &Env, id: BytesN<32>) -> Option<Owed> {
        e.storage().persistent().get(&Key::Owed(id))
    }

    pub fn get_config(e: &Env) -> Config {
        config(e)
    }

    /// Current prices for a pair, or None if either is missing, stale or invalid.
    pub fn get_quote(e: &Env, collateral: Address, cash: Address) -> Option<Quote> {
        pair_quote(e, &collateral, &cash)
    }
}

fn registry(e: &Env) -> RegistryClient<'_> {
    RegistryClient::new(e, &e.storage().instance().get(&Key::Registry).unwrap())
}

fn config(e: &Env) -> Config {
    e.storage().instance().get(&Key::Config).unwrap()
}

fn feed(e: &Env, token: &Address) -> Feed {
    e.storage()
        .instance()
        .get(&Key::Feed(token.clone()))
        .unwrap_or_else(|| panic_with_error!(e, LoanError::UnsupportedToken))
}

fn quote(e: &Env, t: &Terms) -> Option<Quote> {
    pair_quote(e, &t.collateral, &t.cash)
}

fn pair_quote(e: &Env, collateral: &Address, cash: &Address) -> Option<Quote> {
    let (collateral_price, collateral_scale) = price::read(e, &feed(e, collateral))?;
    let (cash_price, cash_scale) = price::read(e, &feed(e, cash))?;
    Some(Quote { collateral_price, collateral_scale, cash_price, cash_scale })
}

/// Releases whatever is left of a pledge and returns how much that was.
fn unlock_rest(e: &Env, lien_id: BytesN<32>) -> i128 {
    match registry(e).get_lien(&lien_id) {
        Some(lien) => {
            registry(e).release(&lien_id, &lien.amount);
            lien.amount
        }
        None => 0,
    }
}

/// Loads and closes a loan. A later failure reverts the whole call.
fn take(e: &Env, id: BytesN<32>) -> Loan {
    let key = Key::Loan(id);
    let loan = e
        .storage()
        .persistent()
        .get(&key)
        .unwrap_or_else(|| panic_with_error!(e, LoanError::NotFound));
    e.storage().persistent().remove(&key);
    loan
}

fn take_offer(e: &Env, id: BytesN<32>) -> Terms {
    let loan = take(e, id);
    if !loan.active.is_empty() {
        panic_with_error!(e, LoanError::AlreadyAccepted);
    }
    loan.terms
}

fn take_active(e: &Env, id: BytesN<32>) -> (Terms, Active) {
    let loan = take(e, id);
    match loan.active.first() {
        Some(a) => (loan.terms, a),
        None => panic_with_error!(e, LoanError::NotAccepted),
    }
}

fn put<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(e: &Env, key: &Key, value: &V) {
    e.storage().persistent().set(key, value);
    e.storage().persistent().extend_ttl(key, TTL - 17_280, TTL);
}
