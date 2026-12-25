extern crate std;
use demo_compliance::{ComplianceContract, ComplianceContractClient};
use demo_identity::{DemoIdentity, DemoIdentityClient};
use demo_oracle::{DemoOracle, DemoOracleClient};
use demo_token::{RWATokenContract, RWATokenContractClient};
use enforcer::{EnforcerContract, EnforcerContractClient};
use interfaces::Asset;
use pledge_registry::{PledgeError, PledgeRegistry, PledgeRegistryClient};
use soroban_sdk::{
    symbol_short,
    testutils::{
        Address as _, AuthorizedFunction, EnvTestConfig, IssuerFlags, Ledger as _, MockAuth,
        MockAuthInvoke,
    },
    token::{StellarAssetClient, TokenClient},
    vec, Address, BytesN, Env, Error, IntoVal, InvokeError, String, Symbol, TryFromVal,
};
use stellar_tokens::rwa::compliance::ComplianceHook;

use crate::{Config, Feed, LoanContract, LoanContractClient, LoanError, Quote, Terms};

const DUE: u64 = 1_000;
const MAX_AGE: u64 = 2_000;
const GRACE: u64 = 5_000;
const ONE: i128 = 100_000_000_000_000; // $1 with 14 decimals
const CASH_ONE: i128 = 10_000_000; // $1 with 7 decimals

struct T {
    e: Env,
    issuer: Address,
    lender: Address,
    borrower: Address,
    other: Address,
    fund: RWATokenContractClient<'static>,
    cash: TokenClient<'static>,
    comp: ComplianceContractClient<'static>,
    ident: DemoIdentityClient<'static>,
    reg: PledgeRegistryClient<'static>,
    enf: EnforcerContractClient<'static>,
    loan: LoanContractClient<'static>,
    nav: DemoOracleClient<'static>,
    fx: DemoOracleClient<'static>,
}

fn setup() -> T {
    // No snapshot files: they are slow to write and nobody reads them.
    let e = Env::new_with_config(EnvTestConfig { capture_snapshot_at_drop: false, ..Default::default() });
    e.mock_all_auths();
    let a = || Address::generate(&e);
    let (issuer, lender, borrower, other) = (a(), a(), a(), a());
    let ident = DemoIdentityClient::new(&e, &e.register(DemoIdentity, (&issuer,)));
    let comp = ComplianceContractClient::new(&e, &e.register(ComplianceContract, (&issuer, &issuer)));
    let fund = RWATokenContractClient::new(
        &e,
        &e.register(
            RWATokenContract,
            (
                String::from_str(&e, "Demo Fund"),
                String::from_str(&e, "DFUND"),
                &issuer,
                &issuer,
                &comp.address,
                &ident.address,
            ),
        ),
    );
    let reg = PledgeRegistryClient::new(&e, &e.register(PledgeRegistry, (&issuer,)));
    let enf = EnforcerContractClient::new(&e, &e.register(EnforcerContract, (&reg.address,)));
    comp.bind_token(&fund.address, &issuer);
    comp.add_module_to(&ComplianceHook::Transferred, &reg.address, &issuer);
    comp.add_module_to(&ComplianceHook::Destroyed, &reg.address, &issuer);
    reg.set_compliance_address(&fund.address, &comp.address, &issuer);
    reg.set_enforcer(&enf.address);
    fund.grant_role(&enf.address, &symbol_short!("seizer"), &issuer);
    for x in [&lender, &borrower, &other] {
        ident.approve_holder(x, &issuer);
    }
    fund.mint(&borrower, &100, &issuer);
    let sac = e.register_stellar_asset_contract_v2(issuer.clone());
    sac.issuer().set_flag(IssuerFlags::RevocableFlag);
    let cash = TokenClient::new(&e, &sac.address());
    StellarAssetClient::new(&e, &cash.address).mint(&lender, &1_000);
    StellarAssetClient::new(&e, &cash.address).mint(&borrower, &10);
    // Two oracles with different decimals, so a scaling mistake cannot cancel out.
    let nav = DemoOracleClient::new(&e, &e.register(DemoOracle, (&issuer, 14u32)));
    let fx = DemoOracleClient::new(&e, &e.register(DemoOracle, (&issuer, 7u32)));
    nav.set_price(&Asset::Stellar(fund.address.clone()), &ONE, &0);
    fx.set_price(&Asset::Stellar(cash.address.clone()), &CASH_ONE, &0);
    let feed = |token: &Address, oracle: &Address| Feed {
        token: token.clone(),
        oracle: oracle.clone(),
        asset: Asset::Stellar(token.clone()),
        max_age: MAX_AGE,
    };
    let loan = LoanContractClient::new(
        &e,
        &e.register(
            LoanContract,
            (
                &reg.address,
                &enf.address,
                Config { max_ltv_bps: 9_000, penalty_bps: 100, price_grace: GRACE },
                vec![&e, feed(&fund.address, &nav.address), feed(&cash.address, &fx.address)],
            ),
        ),
    );
    T { issuer, lender, borrower, other, fund, cash, comp, ident, reg, enf, loan, nav, fx, e }
}

impl T {
    fn terms(&self, collateral: i128) -> Terms {
        Terms {
            lender: self.lender.clone(),
            borrower: self.borrower.clone(),
            cash: self.cash.address.clone(),
            principal: 50,
            repay_amount: 51,
            collateral: self.fund.address.clone(),
            collateral_amount: collateral,
            due: DUE,
        }
    }
    fn open(&self, collateral: i128) -> BytesN<32> {
        let id = self.loan.offer(&self.terms(collateral));
        self.loan.accept(&id);
        id
    }
    fn past_due(&self) {
        self.e.ledger().set_timestamp(DUE + 1);
    }
    fn nav(&self, price: i128, at: u64) {
        self.nav.set_price(&Asset::Stellar(self.fund.address.clone()), &price, &at);
    }
    fn fx(&self, price: i128, at: u64) {
        self.fx.set_price(&Asset::Stellar(self.cash.address.clone()), &price, &at);
    }
    fn free(&self) -> i128 {
        self.fund.balance(&self.borrower) - self.reg.pledged(&self.fund.address, &self.borrower)
    }
    fn pledge(&self, to: &Address, amount: i128) -> BytesN<32> {
        self.reg.pledge(&self.borrower, &self.fund.address, to, to, &amount, &DUE)
    }
    fn send(&self, amount: i128) -> bool {
        self.fund.try_transfer(&self.borrower, &self.other, &amount).is_ok()
    }
}

fn is_err<A: std::fmt::Debug, B: std::fmt::Debug>(
    r: Result<Result<A, B>, Result<Error, InvokeError>>,
    code: u32,
) {
    match r {
        Err(Ok(err)) => assert_eq!(err, Error::from_contract_error(code)),
        x => panic!("expected contract error {code}, got {x:?}"),
    }
}

#[test]
fn collateral_stays_in_wallet_and_only_the_pledged_part_is_locked() {
    let t = setup();
    t.open(60);
    assert_eq!(t.fund.balance(&t.borrower), 100);
    assert_eq!(t.cash.balance(&t.borrower), 60);
    is_err(t.fund.try_transfer(&t.borrower, &t.other, &41), PledgeError::TokensPledged as u32);
    assert!(t.send(40));
    assert!(!t.send(1));
}

#[test]
fn allowance_and_burn_cannot_get_around_the_lock() {
    let t = setup();
    t.open(60);
    t.fund.approve(&t.borrower, &t.other, &100, &1_000);
    is_err(
        t.fund.try_transfer_from(&t.other, &t.borrower, &t.other, &41),
        PledgeError::TokensPledged as u32,
    );
    is_err(t.fund.try_burn(&t.borrower, &41, &t.issuer), PledgeError::TokensPledged as u32);
    t.fund.burn(&t.borrower, &40, &t.issuer);
    assert_eq!(t.fund.balance(&t.borrower), 60);
}

#[test]
fn repay_unlocks_everything() {
    let t = setup();
    let id = t.open(60);
    t.loan.repay(&id);
    assert_eq!(t.cash.balance(&t.lender), 1_001);
    assert_eq!(t.reg.pledged(&t.fund.address, &t.borrower), 0);
    assert!(t.send(100));
    is_err(t.loan.try_repay(&id), LoanError::NotFound as u32);
}

#[test]
fn default_pays_the_debt_and_unlocks_the_rest() {
    let t = setup();
    let id = t.open(60);
    is_err(t.loan.try_claim_default(&id), LoanError::NotDue as u32);
    t.past_due();
    // Debt 51 plus 1% is 51.51, rounded up to 52 whole units. 8 of 60 come back.
    assert_eq!(t.loan.claim_default(&id), 52);
    assert_eq!(t.fund.balance(&t.lender), 52);
    assert_eq!(t.fund.balance(&t.borrower), 48);
    assert!(t.send(48));
    is_err(t.loan.try_claim_default(&id), LoanError::NotFound as u32);
}

#[test]
fn the_same_tokens_cannot_be_pledged_twice() {
    let t = setup();
    t.pledge(&t.lender, 60);
    is_err(
        t.reg.try_pledge(&t.borrower, &t.fund.address, &t.other, &t.other, &41, &DUE),
        PledgeError::InsufficientFreeBalance as u32,
    );
    t.pledge(&t.other, 40);
    assert_eq!(t.reg.liens_of(&t.fund.address, &t.borrower).len(), 2);
}

#[test]
fn issuer_freeze_and_pledge_are_counted_separately() {
    let t = setup();
    let id = t.pledge(&t.lender, 60);
    t.fund.freeze_partial_tokens(&t.borrower, &30, &t.issuer);
    assert!(!t.send(11));
    assert!(t.send(10));
    // Lifting the issuer's freeze does not lift the pledge.
    t.fund.unfreeze_partial_tokens(&t.borrower, &30, &t.issuer);
    assert!(!t.send(31));
    assert_eq!(t.reg.coverage(&id), 60);
}

#[test]
fn enforcement_respects_an_issuer_freeze() {
    let t = setup();
    let id = t.pledge(&t.lender, 60);
    t.past_due();
    t.fund.set_address_frozen(&t.borrower, &true, &t.issuer);
    is_err(t.enf.try_enforce(&id, &t.lender, &100), PledgeError::OwnerFrozen as u32);
    t.fund.set_address_frozen(&t.borrower, &false, &t.issuer);
    t.fund.freeze_partial_tokens(&t.borrower, &70, &t.issuer);
    assert_eq!(t.enf.enforce(&id, &t.lender, &100), 30);
    assert_eq!(t.fund.get_frozen_tokens(&t.borrower), 70);
    assert_eq!(t.reg.get_lien(&id).unwrap().amount, 30);
}

#[test]
fn older_pledge_is_paid_first_after_an_issuer_seizure() {
    let t = setup();
    let first = t.pledge(&t.lender, 60);
    let second = t.pledge(&t.other, 40);
    t.fund.grant_role(&t.issuer, &symbol_short!("seizer"), &t.issuer);
    t.fund.forced_transfer(&t.borrower, &t.other, &30, &t.issuer);
    assert_eq!((t.reg.coverage(&first), t.reg.coverage(&second)), (60, 10));
    t.past_due();
    assert_eq!(t.enf.enforce(&second, &t.other, &100), 10);
    assert_eq!(t.enf.enforce(&first, &t.lender, &100), 60);
}

#[test]
fn wallet_recovery_carries_the_pledge() {
    let t = setup();
    let id = t.pledge(&t.lender, 60);
    let new = Address::generate(&t.e);
    t.ident.approve_holder(&new, &t.issuer);
    t.ident.set_recovery(&t.borrower, &new);
    t.fund.recover_balance(&t.borrower, &new, &t.issuer);
    assert_eq!(t.reg.pledged(&t.fund.address, &t.borrower), 0);
    assert_eq!(t.reg.pledged(&t.fund.address, &new), 60);
    is_err(t.fund.try_transfer(&new, &t.other, &41), PledgeError::TokensPledged as u32);
    t.past_due();
    assert_eq!(t.enf.enforce(&id, &t.lender, &100), 60);
}

#[test]
fn recovery_into_a_wallet_with_pledges_keeps_the_oldest_first() {
    let t = setup();
    let new = Address::generate(&t.e);
    t.ident.approve_holder(&new, &t.issuer);
    t.fund.mint(&new, &50, &t.issuer);
    let at = |time: u64, owner: &Address| {
        t.e.ledger().set_timestamp(time);
        t.reg.pledge(owner, &t.fund.address, &t.lender, &t.lender, &10, &DUE)
    };
    let expected = [at(10, &t.borrower), at(20, &new), at(30, &t.borrower), at(40, &new)];
    t.ident.set_recovery(&t.borrower, &new);
    t.fund.recover_balance(&t.borrower, &new, &t.issuer);
    let list = t.reg.liens_of(&t.fund.address, &new);
    assert_eq!(list.iter().map(|l| l.id).collect::<std::vec::Vec<_>>(), expected);
    assert!(list.iter().all(|l| l.owner == new));
    assert_eq!(t.reg.pledged(&t.fund.address, &new), 40);
}

/// On the network a transaction fails if someone else changed an entry it was built on.
/// So an offer and a pledge must not write anything that all users share.
#[test]
fn different_users_never_write_the_same_entry() {
    let t = setup();
    // Instance storage of every contract here, where a global counter would live.
    let shared = || {
        let entries = t.e.to_ledger_snapshot().ledger_entries;
        let mut all: std::vec::Vec<_> = entries
            .iter()
            .filter(|(k, _)| std::format!("{k:?}").contains("LedgerKeyContractInstance"))
            .map(|(k, (v, _))| std::format!("{k:?} {:?}", v.data))
            .collect();
        all.sort();
        all
    };
    let before = shared();
    assert!(before.len() >= 8);
    let a = t.open(60);
    let b = t.loan.offer(&t.terms(60));
    assert_ne!(a, b);
    t.pledge(&t.other, 10);
    assert_eq!(shared(), before);
    let liens = t.reg.liens_of(&t.fund.address, &t.borrower);
    assert_ne!(liens.get(0).unwrap().id, liens.get(1).unwrap().id);
}

#[test]
fn no_pledge_when_the_token_does_not_call_the_module() {
    let t = setup();
    t.comp.remove_module_from(&ComplianceHook::Transferred, &t.reg.address, &t.issuer);
    assert!(!t.reg.is_protected(&t.fund.address));
    let id = t.loan.offer(&t.terms(60));
    is_err(t.loan.try_accept(&id), PledgeError::TokenNotProtected as u32);
    assert_eq!(t.cash.balance(&t.borrower), 10);
}

#[test]
fn strangers_cannot_pledge_release_enforce_or_fake_hooks() {
    let t = setup();
    let id = t.pledge(&t.lender, 60);
    t.past_due();
    t.e.set_auths(&[]);
    assert!(t.reg.try_pledge(&t.borrower, &t.fund.address, &t.other, &t.other, &1, &DUE).is_err());
    assert!(t.reg.try_release(&id, &60).is_err());
    assert!(t.reg.try_consume(&id, &60).is_err());
    assert!(t.enf.try_enforce(&id, &t.other, &100).is_err());
    assert!(t.reg.try_set_enforcer(&t.other).is_err());
    let snap = |a: &Address| stellar_tokens::rwa::compliance::AccountSnapshot {
        address: a.clone(),
        balance: 100,
        frozen: 0,
    };
    assert!(t
        .reg
        .try_on_transfer(
            &snap(&t.borrower),
            &snap(&t.other),
            &100,
            &stellar_tokens::rwa::compliance::TransferKind::Recovery,
            &t.fund.address,
        )
        .is_err());
    assert_eq!(t.reg.pledged(&t.fund.address, &t.borrower), 60);
}

#[test]
fn enforcer_link_is_permanent_and_early_enforcement_fails() {
    let t = setup();
    is_err(t.reg.try_set_enforcer(&t.other), PledgeError::EnforcerAlreadySet as u32);
    let id = t.pledge(&t.lender, 60);
    is_err(t.enf.try_enforce(&id, &t.lender, &100), PledgeError::NotYetEnforceable as u32);
}

#[test]
fn an_offer_can_be_cancelled_until_it_is_accepted() {
    let t = setup();
    let id = t.loan.offer(&t.terms(60));
    assert_eq!(t.cash.balance(&t.lender), 950);
    is_err(t.loan.try_repay(&id), LoanError::NotAccepted as u32);
    is_err(t.loan.try_claim_default(&id), LoanError::NotAccepted as u32);
    t.loan.cancel(&id);
    assert_eq!(t.cash.balance(&t.lender), 1_000);
    is_err(t.loan.try_accept(&id), LoanError::NotFound as u32);

    let id = t.open(60);
    is_err(t.loan.try_cancel(&id), LoanError::AlreadyAccepted as u32);
    is_err(t.loan.try_accept(&id), LoanError::AlreadyAccepted as u32);
}

#[test]
fn a_stale_offer_cannot_be_accepted() {
    let t = setup();
    let id = t.loan.offer(&t.terms(60));
    t.past_due();
    is_err(t.loan.try_accept(&id), LoanError::InvalidTerms as u32);
}

#[test]
fn payout_follows_the_price_and_never_exceeds_the_pledge() {
    let t = setup();
    let id = t.open(60);
    t.past_due();
    t.nav(2 * ONE, DUE); // shares doubled: 51.51 / 2 = 25.8
    assert_eq!(t.loan.claim_default(&id), 26);

    let t = setup();
    let id = t.open(60);
    t.past_due();
    t.nav(ONE / 2, DUE); // shares halved: 104 needed, only 60 pledged
    assert_eq!(t.loan.claim_default(&id), 60);
    assert_eq!(t.fund.balance(&t.borrower), 40);
    assert_eq!(t.free(), 40);

    let t = setup();
    let id = t.open(60);
    t.past_due();
    t.fx(CASH_ONE / 10, DUE); // cash token at $0.10: 5.151 needed
    assert_eq!(t.loan.claim_default(&id), 6);
}

#[test]
fn bad_prices_stop_new_loans() {
    for (price, at) in [(0, 10_000), (-ONE, 10_000), (ONE, 7_999), (ONE, 10_061)] {
        let t = setup();
        t.e.ledger().set_timestamp(10_000);
        t.fx(CASH_ONE, 10_000);
        t.nav(price, at);
        let id = t.loan.offer(&Terms { due: 20_000, ..t.terms(60) });
        is_err(t.loan.try_accept(&id), LoanError::NoFreshPrice as u32);
        t.nav(ONE, 8_000);
        t.loan.accept(&id);
    }
    // The cash side is checked too.
    let t = setup();
    t.fx(0, 0);
    let id = t.loan.offer(&t.terms(60));
    is_err(t.loan.try_accept(&id), LoanError::NoFreshPrice as u32);
}

#[test]
fn a_dead_oracle_delays_the_claim_but_cannot_block_it_forever() {
    let t = setup();
    let id = t.open(60);
    t.nav(ONE / 100, 1); // a last, now stale, crash price must not be used
    t.e.ledger().set_timestamp(DUE + GRACE);
    is_err(t.loan.try_claim_default(&id), LoanError::NoFreshPrice as u32);
    t.e.ledger().set_timestamp(DUE + GRACE + 1);
    assert_eq!(t.loan.claim_default(&id), 52);
}

#[test]
fn collateral_must_cover_the_debt_at_the_limit() {
    let t = setup();
    let id = t.loan.offer(&t.terms(56)); // 56 * 90% = 50.4 < 51
    is_err(t.loan.try_accept(&id), LoanError::NotEnoughCollateral as u32);
    t.open(57); // 57 * 90% = 51.3
}

#[test]
fn only_listed_tokens_are_accepted() {
    let t = setup();
    let fake = t.e.register_stellar_asset_contract_v2(t.other.clone()).address();
    let cash = Terms { cash: fake.clone(), ..t.terms(60) };
    is_err(t.loan.try_offer(&cash), LoanError::UnsupportedToken as u32);
    let shares = Terms { collateral: fake, ..t.terms(60) };
    is_err(t.loan.try_offer(&shares), LoanError::UnsupportedToken as u32);
}

#[test]
fn a_frozen_wallet_does_not_trap_the_loan() {
    let t = setup();
    let id = t.open(60);
    t.past_due();
    t.fund.freeze_partial_tokens(&t.borrower, &74, &t.issuer);
    assert_eq!(t.loan.claim_default(&id), 26); // half of the 52 due
    let left = t.loan.get_loan(&id).unwrap().active.first().unwrap().debt;
    assert_eq!(left, 26); // 51 * 26 / 52, rounded up
    assert_eq!(t.reg.pledged(&t.fund.address, &t.borrower), 34);
    t.fund.unfreeze_partial_tokens(&t.borrower, &74, &t.issuer);

    // The borrower can still pay the rest and get every remaining share back.
    StellarAssetClient::new(&t.e, &t.cash.address).mint(&t.borrower, &100);
    t.loan.repay(&id);
    assert_eq!(t.free(), 74);
}

#[test]
fn a_lender_cannot_refuse_repayment_to_grab_the_shares() {
    let t = setup();
    let id = t.open(60);
    let cash_admin = StellarAssetClient::new(&t.e, &t.cash.address);
    cash_admin.set_authorized(&t.lender, &false);
    t.loan.repay(&id);
    assert_eq!(t.free(), 100);
    assert_eq!(t.loan.get_owed(&id).unwrap().amount, 51);
    t.past_due();
    is_err(t.loan.try_claim_default(&id), LoanError::NotFound as u32);
    assert!(t.loan.try_withdraw(&id).is_err());
    cash_admin.set_authorized(&t.lender, &true);
    t.loan.withdraw(&id);
    assert_eq!(t.cash.balance(&t.lender), 1_001);
    is_err(t.loan.try_withdraw(&id), LoanError::NotFound as u32);
}

#[test]
fn late_repayment_works_until_the_lender_claims() {
    let t = setup();
    let id = t.open(60);
    t.e.ledger().set_timestamp(DUE + 500);
    t.loan.repay(&id);
    assert_eq!(t.free(), 100);
}

#[test]
fn enforcer_never_moves_more_than_the_pledge() {
    let t = setup();
    let id = t.pledge(&t.lender, 60);
    t.past_due();
    is_err(t.enf.try_enforce(&id, &t.lender, &0), PledgeError::InvalidAmount as u32);
    assert_eq!(t.enf.enforce(&id, &t.lender, &i128::MAX), 60);
    assert!(t.enf.try_enforce(&id, &t.lender, &1).is_err());
    assert_eq!(t.fund.balance(&t.borrower), 40);
}

#[test]
fn the_lock_holds_after_a_long_time() {
    let t = setup();
    let id = t.pledge(&t.lender, 60);
    t.e.ledger().set_sequence_number(200 * 17_280);
    assert!(!t.send(41));
    assert_eq!(t.reg.coverage(&id), 60);
}

#[test]
fn large_amounts_do_not_overflow() {
    let e = Env::default();
    let q = Quote {
        collateral_price: 1_050_000_000_000_000_000,
        collateral_scale: 36,
        cash_price: 1_000_000_000_000_000_000,
        cash_scale: 36,
    };
    let trillion = 1_000_000_000_000_i128 * 1_000_000_000_000_000_000;
    let shares = q.shares_for(&e, trillion, 0);
    assert_eq!(shares, 952_380_952_380_952_380_952_380_952_381);
    assert!(q.covers(&e, shares, trillion, 10_000));
    assert!(!q.covers(&e, shares - 1, trillion, 10_000));
}

#[test]
fn the_record_names_the_lender_and_only_the_agent_can_act() {
    let t = setup();
    let id = t.open(60);
    let lien = t.reg.liens_of(&t.fund.address, &t.borrower).first().unwrap();
    assert_eq!((&lien.secured_party, &lien.agent), (&t.lender, &t.loan.address));
    // The holder cannot be the agent of a pledge on its own shares.
    let own = t.reg.try_pledge(&t.borrower, &t.fund.address, &t.lender, &t.borrower, &1, &DUE);
    is_err(own, PledgeError::InvalidParty as u32);
    // The lender must go through the loan's rules, so it cannot skip the price check.
    t.past_due();
    t.e.mock_auths(&[MockAuth {
        address: &t.lender,
        invoke: &MockAuthInvoke {
            contract: &t.enf.address,
            fn_name: "enforce",
            args: (&lien.id, &t.lender, 60_i128).into_val(&t.e),
            sub_invokes: &[],
        },
    }]);
    assert!(t.enf.try_enforce(&lien.id, &t.lender, &60).is_err());
    t.e.mock_all_auths();
    assert_eq!(t.loan.claim_default(&id), 52);
}

#[test]
fn default_settles_without_any_issuer_power() {
    let t = setup();
    t.fund.revoke_role(&t.enf.address, &symbol_short!("seizer"), &t.issuer);
    let id = t.open(60);
    t.past_due();
    assert_eq!(t.loan.claim_default(&id), 52);
    assert_eq!((t.fund.balance(&t.lender), t.free()), (52, 48));
}

#[test]
fn a_pledge_signed_a_few_ledgers_ago_is_still_valid() {
    let t = setup();
    // What the holder signs for the nested `approve` call.
    let signed = || {
        let auths = t.e.auths();
        let calls = &auths[0].1.sub_invocations;
        assert_eq!(calls.len(), 1);
        let AuthorizedFunction::Contract((_, name, args)) = &calls[0].function else { panic!() };
        assert_eq!(*name, Symbol::new(&t.e, "approve"));
        u32::try_from_val(&t.e, &args.get(3).unwrap()).unwrap()
    };
    t.e.ledger().set_sequence_number(1_000_000);
    let id = t.pledge(&t.lender, 10);
    let first = signed();
    t.reg.release(&id, &10);
    t.e.ledger().set_sequence_number(1_000_012);
    t.pledge(&t.lender, 10);
    assert_eq!(signed(), first);
}

#[test]
fn revoking_the_allowance_does_not_free_the_shares() {
    let t = setup();
    let until = t.e.ledger().max_live_until_ledger();
    let role = symbol_short!("seizer");
    let id = t.open(60);
    t.fund.approve(&t.borrower, &t.enf.address, &0, &until);
    assert!(!t.send(41));
    t.past_due();
    // Module only: the lender cannot take the shares, but the borrower cannot use them.
    t.fund.revoke_role(&t.enf.address, &role, &t.issuer);
    assert!(t.loan.try_claim_default(&id).is_err());
    assert_eq!(t.reg.pledged(&t.fund.address, &t.borrower), 60);
    assert!(!t.send(41));
    // With the issuer's backing, revoking does not help the borrower at all.
    t.fund.grant_role(&t.enf.address, &role, &t.issuer);
    assert_eq!(t.loan.claim_default(&id), 52);
}

#[test]
fn an_older_pledge_settles_even_if_a_freeze_leaves_younger_ones_short() {
    let t = setup();
    t.fund.revoke_role(&t.enf.address, &symbol_short!("seizer"), &t.issuer);
    let first = t.reg.pledge(&t.borrower, &t.fund.address, &t.lender, &t.lender, &60, &DUE);
    let second = t.reg.pledge(&t.borrower, &t.fund.address, &t.other, &t.other, &40, &DUE);
    t.fund.freeze_partial_tokens(&t.borrower, &30, &t.issuer);
    t.past_due();
    assert_eq!(t.enf.enforce(&second, &t.other, &40), 10);
    assert_eq!(t.enf.enforce(&first, &t.lender, &60), 60);
}

#[test]
fn playground_only_touches_the_wallet_that_signs() {
    use demo_playground::{DemoPlayground, DemoPlaygroundClient, PlaygroundError};
    let t = setup();
    let cash = TokenClient::new(&t.e, &t.e.register(demo_cash::DemoCash, ()));
    let play = DemoPlaygroundClient::new(
        &t.e,
        &t.e.register(DemoPlayground, (&t.fund.address, &t.ident.address, &cash.address)),
    );
    let me = Address::generate(&t.e);
    assert!(t.ident.try_approve_holder(&me, &play.address).is_err());
    t.ident.add_approver(&play.address);
    t.fund.grant_role(&play.address, &symbol_short!("manager"), &t.issuer);

    is_err(play.try_set_freeze(&me, &1), PlaygroundError::NotJoined as u32);
    play.join(&me, &true);
    assert_eq!(t.e.auths()[0].0, me);
    assert_eq!(t.fund.balance(&me), demo_playground::BORROWER_SHARES);
    assert_eq!(cash.balance(&me), demo_playground::BORROWER_CASH);
    let lender = Address::generate(&t.e);
    play.join(&lender, &false);
    assert_eq!((t.fund.balance(&lender), cash.balance(&lender)), (0, demo_playground::LENDER_CASH));
    is_err(play.try_join(&me, &true), PlaygroundError::AlreadyJoined as u32);
    play.set_freeze(&me, &30);
    assert_eq!(t.e.auths()[0].0, me);
    play.set_freeze(&me, &10);
    assert_eq!(t.fund.get_frozen_tokens(&me), 10);
    // Lifting the freeze never touches a pledge.
    t.reg.pledge(&me, &t.fund.address, &t.other, &t.other, &60, &DUE);
    play.set_freeze(&me, &0);
    assert_eq!(t.reg.pledged(&t.fund.address, &me), 60);
    t.e.set_auths(&[]);
    assert!(play.try_set_freeze(&me, &5).is_err());
    assert!(play.try_join(&t.other, &true).is_err());
}

#[test]
fn republishing_restamps_but_never_changes_the_price() {
    let t = setup();
    t.e.ledger().set_timestamp(9_000);
    let asset = Asset::Stellar(t.fund.address.clone());
    t.nav.republish(&asset);
    let p = t.nav.lastprice(&asset).unwrap();
    assert_eq!((p.price, p.timestamp), (ONE, 9_000));
}

/// Random calls from every role. After each one the books must still add up.
fn fuzz(seeds: core::ops::Range<u64>) {
    // How often each path succeeded: accept, repay, full claim, partial claim, seizure.
    let mut hits = [0u32; 5];
    for seed in seeds {
        let t = setup();
        StellarAssetClient::new(&t.e, &t.cash.address).mint(&t.borrower, &10_000);
        StellarAssetClient::new(&t.e, &t.cash.address).mint(&t.lender, &10_000);
        t.fund.grant_role(&t.issuer, &symbol_short!("seizer"), &t.issuer);
        // Half the runs: the issuer installed the module and gave the enforcer nothing.
        if seed % 2 == 0 {
            t.fund.revoke_role(&t.enf.address, &symbol_short!("seizer"), &t.issuer);
        }
        let supply = t.fund.total_supply();
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut rnd = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 8) % n
        };
        let (mut now, mut loans, mut liens, mut seized) = (0u64, std::vec::Vec::<BytesN<32>>::new(), std::vec![], false);
        for step in 0..60 {
            let n = rnd(60) as i128 + 1;
            // Mostly recent loans, so repay and claim usually meet an open one.
            let id = match loans.len() {
                0 => BytesN::from_array(&t.e, &[0; 32]),
                n => loans[n.saturating_sub(1 + rnd(3) as usize)].clone(),
            };
            let before_free = {
                let s = t.fund.get_frozen_tokens(&t.borrower);
                t.free() - s
            };
            match rnd(16) {
                0 => {
                    let ok = t.send(n);
                    assert_eq!(ok, n <= before_free, "seed {seed} step {step}");
                }
                1 => {
                    let r = t.reg.try_pledge(&t.borrower, &t.fund.address, &t.other, &t.other, &n, &now);
                    if let Ok(Ok(l)) = r {
                        liens.push(l);
                    }
                }
                2 if !liens.is_empty() => {
                    let _ = t.reg.try_release(&liens[rnd(liens.len() as u64) as usize], &n);
                }
                3 if !liens.is_empty() => {
                    let l = liens[rnd(liens.len() as u64) as usize].clone();
                    let _ = t.enf.try_enforce(&l, &t.other, &n);
                }
                4 => {
                    let _ = t.fund.try_freeze_partial_tokens(&t.borrower, &(n / 3 + 1), &t.issuer);
                }
                5 => {
                    let _ =
                        t.fund.try_unfreeze_partial_tokens(&t.borrower, &(n / 3 + 1), &t.issuer);
                }
                6 if rnd(4) == 0 => {
                    let r = t.fund.try_forced_transfer(&t.borrower, &t.other, &(n / 6 + 1), &t.issuer);
                    seized |= r.is_ok();
                    hits[4] += r.is_ok() as u32;
                }
                7 | 8 => {
                    let terms = Terms {
                        principal: n,
                        repay_amount: n + 1,
                        collateral_amount: n * 2,
                        due: now + 100,
                        ..t.terms(1)
                    };
                    if let Ok(Ok(new)) = t.loan.try_offer(&terms) {
                        hits[0] += t.loan.try_accept(&new).is_ok() as u32;
                        loans.push(new);
                    }
                }
                9 => {
                    hits[1] += t.loan.try_repay(&id).is_ok() as u32;
                }
                10 | 14 => {
                    if t.loan.try_claim_default(&id).is_ok() {
                        hits[if t.loan.get_loan(&id).is_some() { 3 } else { 2 }] += 1;
                    }
                }
                // The wallet is frozen down to a few tokens just before the claim.
                15 => {
                    let room = t.fund.balance(&t.borrower)
                        - t.fund.get_frozen_tokens(&t.borrower);
                    let _ = t.fund.try_freeze_partial_tokens(
                        &t.borrower,
                        &(room - n / 6 - 1).max(0),
                        &t.issuer,
                    );
                    now += 101;
                    t.e.ledger().set_timestamp(now);
                    if t.loan.try_claim_default(&id).is_ok() {
                        hits[if t.loan.get_loan(&id).is_some() { 3 } else { 2 }] += 1;
                    }
                    let _ = t.fund.try_unfreeze_partial_tokens(
                        &t.borrower,
                        &t.fund.get_frozen_tokens(&t.borrower),
                        &t.issuer,
                    );
                }
                11 => {
                    let _ = t.loan.try_cancel(&id);
                }
                13 if rnd(4) == 0 => {
                    let until = t.e.ledger().max_live_until_ledger();
                    t.fund.approve(&t.borrower, &t.enf.address, &0, &until);
                }
                12 => {
                    t.nav(ONE / 2 + ONE * rnd(100) as i128 / 100, now);
                    t.fx(CASH_ONE, now);
                }
                _ => {
                    now += rnd(150);
                    t.e.ledger().set_timestamp(now);
                }
            }
            let pledged = t.reg.pledged(&t.fund.address, &t.borrower);
            let list = t.reg.liens_of(&t.fund.address, &t.borrower);
            assert_eq!(pledged, list.iter().map(|l| l.amount).sum::<i128>());
            assert!(list.iter().all(|l| l.amount > 0));
            assert!(seized || t.fund.balance(&t.borrower) >= pledged, "seed {seed} step {step}");
            assert_eq!(t.fund.total_supply(), supply);
            let mut waiting = 0;
            let mut open_liens = 0;
            for i in &loans {
                if let Some(l) = t.loan.get_loan(i) {
                    match l.active.first() {
                        None => waiting += l.terms.principal,
                        Some(a) => {
                            // Every open loan still has its pledge, with something in it.
                            assert!(t.reg.get_lien(&a.lien_id).is_some());
                            assert!(a.debt > 0);
                            open_liens += 1;
                        }
                    }
                }
            }
            assert_eq!(t.cash.balance(&t.loan.address), waiting);
            // No pledge is left behind by a closed loan.
            let ours = list.iter().filter(|l| l.agent == t.loan.address).count();
            assert_eq!(ours, open_liens, "seed {seed} step {step}");
        }
    }
    // A random test that never reaches a path proves nothing about it.
    std::eprintln!("hits {hits:?}");
    assert!(hits.iter().all(|h| *h > 0), "path never reached: {hits:?}");
}

macro_rules! fuzz_shards {
    ($($name:ident $range:expr),*) => { $(#[test] fn $name() { fuzz($range); })* };
}
// Split so the shards run in parallel.
fuzz_shards!(fuzz_a 1..26, fuzz_b 26..51, fuzz_c 51..76, fuzz_d 76..101, fuzz_e 101..126, fuzz_f 126..151, fuzz_g 151..176, fuzz_h 176..201);
