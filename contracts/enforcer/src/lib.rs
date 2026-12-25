#![no_std]
//! The only contract that needs the token's forced-transfer role. It can move no
//! more than what the registry says is pledged, due and covered, and only when the
//! secured party asks. It has no admin.
use interfaces::RegistryClient;
use soroban_sdk::{
    contract, contracterror, contractimpl, panic_with_error, symbol_short, Address, Env, Symbol,
};
use stellar_tokens::rwa::RWATokenClient;

const REGISTRY: Symbol = symbol_short!("registry");

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum EnforcerError {
    LienNotFound = 1,
}

#[contract]
pub struct EnforcerContract;

#[contractimpl]
impl EnforcerContract {
    pub fn __constructor(e: &Env, registry: Address) {
        e.storage().instance().set(&REGISTRY, &registry);
    }

    pub fn registry(e: &Env) -> Address {
        e.storage().instance().get(&REGISTRY).unwrap()
    }

    /// Moves up to `amount` pledged tokens to `to` and returns how much moved.
    pub fn enforce(e: &Env, lien_id: u64, to: Address, amount: i128) -> i128 {
        let registry = RegistryClient::new(e, &Self::registry(e));
        let Some(lien) = registry.get_lien(&lien_id) else {
            panic_with_error!(e, EnforcerError::LienNotFound);
        };
        lien.secured_party.require_auth();
        let amount = registry.consume(&lien_id, &amount);
        RWATokenClient::new(e, &lien.token).forced_transfer(
            &lien.owner,
            &to,
            &amount,
            &e.current_contract_address(),
        );
        amount
    }
}
