#![no_std]
//! Moves pledged tokens to the lender after a default. It can move no more than what
//! the registry says is pledged, due and covered, and only when the pledge's
//! agent asks. It has no admin.
//!
//! It spends the allowance the holder signed together with the pledge. If the holder
//! revoked it, the tokens stay locked, and the enforcer falls back to a forced
//! transfer, which works only if the issuer gave it that role.
use interfaces::RegistryClient;
use soroban_sdk::{
    contract, contracterror, contractimpl, panic_with_error, symbol_short, token::TokenClient,
    Address, BytesN, Env, Symbol,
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
    pub fn enforce(e: &Env, lien_id: BytesN<32>, to: Address, amount: i128) -> i128 {
        let registry = RegistryClient::new(e, &Self::registry(e));
        let Some(lien) = registry.get_lien(&lien_id) else {
            panic_with_error!(e, EnforcerError::LienNotFound);
        };
        lien.agent.require_auth();
        let amount = registry.consume(&lien_id, &amount);
        let me = e.current_contract_address();
        let token = TokenClient::new(e, &lien.token);
        if token.allowance(&lien.owner, &me) >= amount {
            token.transfer_from(&me, &lien.owner, &to, &amount);
        } else {
            RWATokenClient::new(e, &lien.token).forced_transfer(&lien.owner, &to, &amount, &me);
        }
        amount
    }
}
