#![no_std]
//! A second lending app on the same registry, for a bank that pays by wire: only the
//! pledge is on chain. It shows how little an app needs. The shares never leave the
//! holder's wallet, and pledges made through other apps on that wallet are respected.
use interfaces::{EnforcerClient, RegistryClient};
use soroban_sdk::{contract, contractimpl, symbol_short, Address, BytesN, Env};

#[contract]
pub struct Desk;

#[contractimpl]
impl Desk {
    /// Fixed for good. If callers could name the registry, a fake one could tell this
    /// desk that someone else's pledge is theirs to collect.
    pub fn __constructor(e: Env, registry: Address, enforcer: Address) {
        e.storage().instance().set(&symbol_short!("lienhold"), &(registry, enforcer));
    }

    /// The holder pledges shares to a bank. They stay in the holder's wallet.
    pub fn open(e: Env, holder: Address, fund: Address, bank: Address, shares: i128, due: u64) -> BytesN<32> {
        holder.require_auth();
        let agent = e.current_contract_address();
        lienhold(&e).0.pledge(&holder, &fund, &bank, &agent, &shares, &due, &0)
    }

    /// The bank got its money back.
    pub fn close(e: Env, pledge: BytesN<32>) {
        let (registry, _) = lienhold(&e);
        let on_record = registry.get_lien(&pledge).unwrap();
        on_record.secured_party.require_auth();
        registry.release(&pledge, &on_record.amount);
    }

    /// It is past the due date and the bank was not paid.
    pub fn collect(e: Env, pledge: BytesN<32>) -> i128 {
        let (registry, enforcer) = lienhold(&e);
        let on_record = registry.get_lien(&pledge).unwrap();
        on_record.secured_party.require_auth();
        enforcer.enforce(&pledge, &on_record.secured_party, &on_record.amount)
    }
}

fn lienhold(e: &Env) -> (RegistryClient<'_>, EnforcerClient<'_>) {
    let (registry, enforcer): (Address, Address) = e.storage().instance().get(&symbol_short!("lienhold")).unwrap();
    (RegistryClient::new(e, &registry), EnforcerClient::new(e, &enforcer))
}

#[cfg(test)]
mod test;
