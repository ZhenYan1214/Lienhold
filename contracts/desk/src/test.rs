extern crate std;
use demo_compliance::{ComplianceContract, ComplianceContractClient};
use demo_identity::{DemoIdentity, DemoIdentityClient};
use demo_token::{RWATokenContract, RWATokenContractClient};
use enforcer::EnforcerContract;
use pledge_registry::{PledgeRegistry, PledgeRegistryClient};
use soroban_sdk::{
    testutils::{Address as _, EnvTestConfig, Ledger as _, MockAuth, MockAuthInvoke},
    Address, BytesN, Env, IntoVal, String,
};
use stellar_tokens::rwa::compliance::ComplianceHook;

use crate::{Desk, DeskClient};

const DUE: u64 = 1_000;

struct T {
    e: Env,
    holder: Address,
    bank: Address,
    other: Address,
    fund: RWATokenContractClient<'static>,
    reg: PledgeRegistryClient<'static>,
    desk: DeskClient<'static>,
}

/// A wallet with 100 shares, a bank, and a desk on a token that asks the registry.
fn setup() -> T {
    let e = Env::new_with_config(EnvTestConfig { capture_snapshot_at_drop: false });
    e.mock_all_auths();
    e.cost_estimate().budget().reset_unlimited();
    let a = || Address::generate(&e);
    let (issuer, holder, bank, other) = (a(), a(), a(), a());
    let ident = DemoIdentityClient::new(&e, &e.register(DemoIdentity, (&issuer,)));
    let comp = ComplianceContractClient::new(&e, &e.register(ComplianceContract, (&issuer, &issuer)));
    let (name, symbol) = (String::from_str(&e, "Demo Fund"), String::from_str(&e, "DFUND"));
    let token = e.register(RWATokenContract, (name, symbol, &issuer, &issuer, &comp.address, &ident.address));
    let fund = RWATokenContractClient::new(&e, &token);
    let reg = PledgeRegistryClient::new(&e, &e.register(PledgeRegistry, (&issuer,)));
    let enforcer = e.register(EnforcerContract, (&reg.address,));
    comp.bind_token(&fund.address, &issuer);
    comp.add_module_to(&ComplianceHook::Transferred, &reg.address, &issuer);
    comp.add_module_to(&ComplianceHook::Destroyed, &reg.address, &issuer);
    reg.set_compliance_address(&fund.address, &comp.address, &issuer);
    reg.set_enforcer(&enforcer);
    for x in [&holder, &bank, &other] {
        ident.approve_holder(x, &issuer);
    }
    fund.mint(&holder, &100, &issuer);
    let desk = DeskClient::new(&e, &e.register(Desk, (&reg.address, &enforcer)));
    T { e, holder, bank, other, fund, reg, desk }
}

impl T {
    fn open(&self, shares: i128) -> BytesN<32> {
        self.desk.open(&self.holder, &self.fund.address, &self.bank, &shares, &DUE)
    }
    /// From here on, only `who` signs, and only this one call.
    fn only(&self, who: &Address, fn_name: &'static str, pledge: &BytesN<32>) {
        let args = (pledge.clone(),).into_val(&self.e);
        let invoke = MockAuthInvoke { contract: &self.desk.address, fn_name, args, sub_invokes: &[] };
        self.e.mock_auths(&[MockAuth { address: who, invoke: &invoke }]);
    }
}

#[test]
fn the_token_refuses_pledged_shares_until_the_bank_closes() {
    let t = setup();
    let pledge = t.open(60);
    assert_eq!(t.fund.balance(&t.holder), 100);
    assert!(t.fund.try_transfer(&t.holder, &t.other, &41).is_err());
    t.fund.transfer(&t.holder, &t.other, &40);
    t.only(&t.bank, "close", &pledge);
    t.desk.close(&pledge);
    assert_eq!(t.reg.pledged(&t.fund.address, &t.holder), 0);
}

#[test]
fn the_bank_collects_only_after_the_due_date() {
    let t = setup();
    let pledge = t.open(60);
    t.e.ledger().set_timestamp(DUE);
    assert!(t.desk.try_collect(&pledge).is_err());
    t.e.ledger().set_timestamp(DUE + 1);
    t.only(&t.bank, "collect", &pledge);
    assert_eq!(t.desk.collect(&pledge), 60);
    assert_eq!((t.fund.balance(&t.bank), t.fund.balance(&t.holder)), (60, 40));
}

#[test]
fn nobody_else_can_close_or_collect() {
    let t = setup();
    let pledge = t.open(60);
    t.e.ledger().set_timestamp(DUE + 1);
    for who in [&t.holder, &t.other] {
        t.only(who, "close", &pledge);
        assert!(t.desk.try_close(&pledge).is_err());
        t.only(who, "collect", &pledge);
        assert!(t.desk.try_collect(&pledge).is_err());
    }
    assert_eq!(t.fund.balance(&t.holder), 100);
}

#[test]
fn two_apps_share_one_record() {
    let t = setup();
    // The other bank uses no app at all: it is its own agent.
    let first = t.reg.pledge(&t.holder, &t.fund.address, &t.other, &t.other, &70, &DUE, &0);
    assert!(t.desk.try_open(&t.holder, &t.fund.address, &t.bank, &31, &DUE).is_err());
    let second = t.open(30);
    let on_record = t.reg.liens_of(&t.fund.address, &t.holder);
    assert_eq!((on_record.get(0).unwrap().id, on_record.get(1).unwrap().id), (first.clone(), second.clone()));
    // The desk may not touch a pledge that another agent looks after.
    t.e.ledger().set_timestamp(DUE + 1);
    t.only(&t.other, "collect", &first);
    assert!(t.desk.try_collect(&first).is_err());
    t.only(&t.other, "close", &first);
    assert!(t.desk.try_close(&first).is_err());
    t.only(&t.bank, "collect", &second);
    assert_eq!(t.desk.collect(&second), 30);
    assert_eq!(t.reg.pledged(&t.fund.address, &t.holder), 70);
}

/// The guide shows this contract. A guide that drifts from the code teaches mistakes.
#[test]
fn the_guide_shows_this_code() {
    let code = include_str!("lib.rs").replace("\r\n", "\n");
    let guide = include_str!("../../interfaces/README.md").replace("\r\n", "\n");
    let start = code.find("#[contract]").unwrap();
    let end = code.find("\n#[cfg(test)]").unwrap();
    assert!(guide.contains(code[start..end].trim_end()));
}
