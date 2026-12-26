#![no_std]
//! Example lender app: a fixed-term loan between two parties, secured by a pledge.
//! It never holds the collateral. On default the lender gets shares worth the debt
//! plus a fixed penalty, and every other share is unlocked for the borrower.
//!
//! If the shares lose value, the lender can make a margin call. The borrower then has a
//! fixed time to add shares or pay part of the debt. Only after that can the lender
//! collect before the due date.
//!
//! There is no admin. Price feeds and limits are fixed at deployment.
use interfaces::{EnforcerClient, RegistryClient};
pub use interfaces::{Config, Feed};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, xdr::ToXdr, Address, BytesN, Env, Vec,
};
use stellar_tokens::rwa::{identity_verification::IdentityVerifierClient, RWATokenClient};

mod price;
#[cfg(test)]
mod test;
pub use price::Quote;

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
    AlreadyCalled = 10,
    StillCovered = 11,
    NoMarginCall = 12,
    TooManyPledges = 13,
    LenderNotApproved = 14,
    TermTooLong = 15,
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
    /// The first pledge, then one more for each time the borrower added shares.
    pub lien_ids: Vec<BytesN<32>>,
    /// What is still owed. Falls when part is paid or collected.
    pub debt: i128,
    pub start_quote: Quote,
    /// Set while a margin call is open: the borrower has until this time (unix seconds).
    pub called_until: Option<u64>,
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

#[contractevent]
pub struct MarginCalled {
    #[topic]
    pub loan_id: BytesN<32>,
    #[topic]
    pub borrower: Address,
    pub until: u64,
}

#[contractevent]
pub struct MarginCallEnded {
    #[topic]
    pub loan_id: BytesN<32>,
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
/// The first pledge plus four additions. Keeps a claim cheap enough to run.
const MAX_PLEDGES: u32 = 5;
/// 120 days. The allowance that settles a default lasts at least 150 days, so the lender
/// always has a month after the due date to collect.
const MAX_TERM: u64 = 120 * 86_400;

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
        // The gap between the two levels keeps a loan from being called the moment it starts.
        if config.max_ltv_bps == 0
            || config.margin_ltv_bps <= config.max_ltv_bps
            || config.margin_ltv_bps > 10_000
            || config.notice == 0
            || config.penalty_bps > 1_000
        {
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
        if terms.due - e.ledger().timestamp() > MAX_TERM {
            panic_with_error!(e, LoanError::TermTooLong);
        }
        feed(e, &terms.cash);
        feed(e, &terms.collateral);
        // A lender the issuer has not approved could never receive the shares. Better to
        // learn that now than after a default.
        let verifier = RWATokenClient::new(e, &terms.collateral).identity_verifier();
        let verifier = IdentityVerifierClient::new(e, &verifier);
        if !matches!(verifier.try_verify_identity(&terms.lender), Ok(Ok(()))) {
            panic_with_error!(e, LoanError::LenderNotApproved);
        }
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
        let lien_ids = Vec::from_array(e, [pledge(e, &t, t.collateral_amount)]);
        let me = e.current_contract_address();
        TokenClient::new(e, &t.cash).transfer(&me, &t.borrower, &t.principal);
        let a = Active { lien_ids, debt: t.repay_amount, start_quote, called_until: None };
        keep(e, id, t, a);
    }

    /// The shares lost value and the debt is above the margin level: the lender asks for
    /// more. Returns until when the borrower can answer. Needs a fresh price.
    pub fn margin_call(e: &Env, id: BytesN<32>) -> u64 {
        let (t, mut a) = take_active(e, id.clone());
        t.lender.require_auth();
        if a.called_until.is_some() {
            panic_with_error!(e, LoanError::AlreadyCalled);
        }
        let q = quote(e, &t).unwrap_or_else(|| panic_with_error!(e, LoanError::NoFreshPrice));
        if q.covers(e, pledged(e, &a), a.debt, config(e).margin_ltv_bps) {
            panic_with_error!(e, LoanError::StillCovered);
        }
        let mut until = 0;
        for lien_id in a.lien_ids.iter() {
            until = registry(e).give_notice(&lien_id);
        }
        a.called_until = Some(until);
        let borrower = t.borrower.clone();
        keep(e, id.clone(), t, a);
        MarginCalled { loan_id: id, borrower, until }.publish(e);
        until
    }

    /// The borrower pledges more shares. This is a new pledge that ranks after the ones
    /// already on the wallet, so it never pushes another lender back. During a margin
    /// call it must be enough to end the call.
    pub fn add_collateral(e: &Env, id: BytesN<32>, amount: i128) {
        let (t, mut a) = take_active(e, id.clone());
        t.borrower.require_auth();
        if a.lien_ids.len() >= MAX_PLEDGES {
            panic_with_error!(e, LoanError::TooManyPledges);
        }
        a.lien_ids.push_back(pledge(e, &t, amount));
        if a.called_until.is_some() && !end_call(e, &id, &t, &mut a) {
            panic_with_error!(e, LoanError::NotEnoughCollateral);
        }
        keep(e, id, t, a);
    }

    /// The borrower pays part of the debt. The pledge stays as it is. This ends a margin
    /// call if it is enough, and counts either way.
    pub fn pay_down(e: &Env, id: BytesN<32>, amount: i128) {
        let (t, mut a) = take_active(e, id.clone());
        t.borrower.require_auth();
        if amount <= 0 || amount >= a.debt {
            panic_with_error!(e, LoanError::InvalidTerms);
        }
        pay_lender(e, &id, &t, amount);
        a.debt -= amount;
        end_call(e, &id, &t, &mut a);
        keep(e, id, t, a);
    }

    /// The borrower takes back pledged shares the loan no longer needs, for example after
    /// the price recovered or part of the debt was paid. Newest pledge first. What stays
    /// must cover the debt at the starting level, at a fresh price.
    pub fn remove_collateral(e: &Env, id: BytesN<32>, amount: i128) {
        let (t, mut a) = take_active(e, id.clone());
        t.borrower.require_auth();
        if a.called_until.is_some() {
            panic_with_error!(e, LoanError::AlreadyCalled);
        }
        let held = pledged(e, &a);
        if amount <= 0 || amount >= held || e.ledger().timestamp() > t.due {
            panic_with_error!(e, LoanError::InvalidTerms);
        }
        // Shares the issuer froze or seized do not count as cover here.
        let usable: i128 = a.lien_ids.iter().map(|l| registry(e).coverage(&l)).sum();
        let q = quote(e, &t).unwrap_or_else(|| panic_with_error!(e, LoanError::NoFreshPrice));
        if !q.covers(e, usable.min(held - amount), a.debt, config(e).max_ltv_bps) {
            panic_with_error!(e, LoanError::NotEnoughCollateral);
        }
        let mut left = amount;
        while left > 0 {
            let newest = a.lien_ids.last_unchecked();
            let has = registry(e).get_lien(&newest).map_or(0, |l| l.amount);
            let cut = has.min(left);
            registry(e).release(&newest, &cut);
            if cut == has {
                a.lien_ids.pop_back();
            }
            left -= cut;
        }
        keep(e, id, t, a);
    }

    /// Ends a margin call because the price recovered. Anyone may call.
    pub fn end_margin_call(e: &Env, id: BytesN<32>) {
        let (t, mut a) = take_active(e, id.clone());
        if a.called_until.is_none() {
            panic_with_error!(e, LoanError::NoMarginCall);
        }
        if !end_call(e, &id, &t, &mut a) {
            panic_with_error!(e, LoanError::NotEnoughCollateral);
        }
        keep(e, id, t, a);
    }

    /// Pays the debt and unlocks the pledge, until the lender has claimed. The cash goes
    /// through this contract, so a lender who cannot or will not receive it cannot
    /// block the repayment; it then waits for `withdraw`.
    pub fn repay(e: &Env, id: BytesN<32>) {
        let (t, a) = take_active(e, id.clone());
        t.borrower.require_auth();
        unlock_rest(e, &a);
        pay_lender(e, &id, &t, a.debt);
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

    /// After the due date, or after a margin call ran out unanswered: the lender takes
    /// shares worth the debt plus the penalty, and the rest is unlocked. If the issuer
    /// froze part of the wallet and the payout falls short, the loan stays open for the
    /// unpaid part. Returns the shares paid.
    pub fn claim_default(e: &Env, id: BytesN<32>) -> i128 {
        let (t, mut a) = take_active(e, id.clone());
        t.lender.require_auth();
        let now = e.ledger().timestamp();
        let early = now <= t.due;
        if early && !a.called_until.is_some_and(|until| now > until) {
            panic_with_error!(e, LoanError::NotDue);
        }
        let cfg = config(e);
        let q = match quote(e, &t) {
            Some(q) => q,
            None if now > t.due.saturating_add(cfg.price_grace) => a.start_quote.clone(),
            None => panic_with_error!(e, LoanError::NoFreshPrice),
        };
        let held = pledged(e, &a);
        // The price may have recovered since the call. Then nothing is due yet.
        if early && q.covers(e, held, a.debt, cfg.max_ltv_bps) {
            panic_with_error!(e, LoanError::StillCovered);
        }
        let full = q.shares_for(e, a.debt, cfg.penalty_bps);
        let target = full.min(held);
        let paid = collect(e, &t, &a, target);

        let (unlocked, debt_left) = if paid < target {
            let left = price::unpaid(e, a.debt, paid, full);
            let mut open = Vec::new(e);
            for lien_id in a.lien_ids.iter() {
                if registry(e).get_lien(&lien_id).is_some() {
                    open.push_back(lien_id);
                }
            }
            a.lien_ids = open;
            a.debt = left;
            keep(e, id.clone(), t, a);
            (0, left)
        } else {
            (unlock_rest(e, &a), 0)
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

/// Pledges `amount` for the lender, on record in its name. This contract is only its agent.
fn pledge(e: &Env, t: &Terms, amount: i128) -> BytesN<32> {
    registry(e).pledge(
        &t.borrower,
        &t.collateral,
        &t.lender,
        &e.current_contract_address(),
        &amount,
        &t.due,
        &config(e).notice,
    )
}

/// Shares pledged for a loan, over all its pledges.
fn pledged(e: &Env, a: &Active) -> i128 {
    a.lien_ids.iter().filter_map(|id| registry(e).get_lien(&id)).map(|l| l.amount).sum()
}

/// Ends an open margin call if a fresh price shows the loan is back at the starting level.
fn end_call(e: &Env, id: &BytesN<32>, t: &Terms, a: &mut Active) -> bool {
    if a.called_until.is_none() {
        return false;
    }
    let Some(q) = quote(e, t) else { return false };
    if !q.covers(e, pledged(e, a), a.debt, config(e).max_ltv_bps) {
        return false;
    }
    for lien_id in a.lien_ids.iter() {
        registry(e).withdraw_notice(&lien_id);
    }
    a.called_until = None;
    MarginCallEnded { loan_id: id.clone() }.publish(e);
    true
}

/// Moves up to `target` shares to the lender, oldest pledge first.
fn collect(e: &Env, t: &Terms, a: &Active, target: i128) -> i128 {
    let enforcer: Address = e.storage().instance().get(&Key::Enforcer).unwrap();
    let enforcer = EnforcerClient::new(e, &enforcer);
    let mut paid = 0;
    for lien_id in a.lien_ids.iter() {
        let can = registry(e).coverage(&lien_id).min(target - paid);
        if can > 0 {
            paid += enforcer.enforce(&lien_id, &t.lender, &can);
        }
    }
    if paid == 0 {
        // Nothing can move. Asking anyway fails with the registry's own reason.
        enforcer.enforce(&a.lien_ids.first_unchecked(), &t.lender, &target);
    }
    paid
}

/// Takes cash from the borrower and hands it to the lender. If the lender cannot receive
/// it, it waits here for `withdraw`.
fn pay_lender(e: &Env, id: &BytesN<32>, t: &Terms, amount: i128) {
    let cash = TokenClient::new(e, &t.cash);
    let me = e.current_contract_address();
    cash.transfer(&t.borrower, &me, &amount);
    if !matches!(cash.try_transfer(&me, &t.lender, &amount), Ok(Ok(()))) {
        let key = Key::Owed(id.clone());
        let before = e.storage().persistent().get::<_, Owed>(&key).map_or(0, |o| o.amount);
        let owed = Owed { lender: t.lender.clone(), cash: t.cash.clone(), amount: before + amount };
        put(e, &key, &owed);
    }
}

/// Releases whatever is left of a loan's pledges and returns how much that was.
fn unlock_rest(e: &Env, a: &Active) -> i128 {
    let mut freed = 0;
    for lien_id in a.lien_ids.iter() {
        if let Some(lien) = registry(e).get_lien(&lien_id) {
            registry(e).release(&lien_id, &lien.amount);
            freed += lien.amount;
        }
    }
    freed
}

fn keep(e: &Env, id: BytesN<32>, terms: Terms, a: Active) {
    put(e, &Key::Loan(id), &Loan { terms, active: Vec::from_array(e, [a]) });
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
    let Some(a) = loan.active.first() else {
        panic_with_error!(e, LoanError::NotAccepted);
    };
    let mut terms = loan.terms;
    // If the holder lost the wallet and the issuer moved the balance to a new one, the
    // pledges moved with it. The loan follows, so the new wallet can repay.
    if let Some(lien) = registry(e).get_lien(&a.lien_ids.first_unchecked()) {
        terms.borrower = lien.owner;
    }
    (terms, a)
}

fn put<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(e: &Env, key: &Key, value: &V) {
    e.storage().persistent().set(key, value);
    e.storage().persistent().extend_ttl(key, TTL - 17_280, TTL);
}
