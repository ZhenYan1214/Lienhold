#![no_std]
//! Demo only: lets a visitor play the issuer for their own wallet, without anyone
//! sharing an issuer key. It holds the demo token's manager role and can only
//! approve, fund and freeze the wallet that signs the call.
use soroban_sdk::{
    contract, contractclient, contracterror, contractimpl, contracttype, panic_with_error,
    Address, Env,
};
use stellar_tokens::rwa::RWATokenClient;

/// Shares each new borrower wallet gets: 100, with 7 decimals.
pub const STARTING_SHARES: i128 = 100 * 10_000_000;

#[contractclient(name = "ApproverClient")]
pub trait Approver {
    fn approve_holder(e: Env, account: Address, operator: Address);
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PlaygroundError {
    AlreadyJoined = 1,
    NotJoined = 2,
    InvalidAmount = 3,
}

#[contracttype]
enum Key {
    Token,
    Identity,
    Joined(Address),
}

#[contract]
pub struct DemoPlayground;

#[contractimpl]
impl DemoPlayground {
    pub fn __constructor(e: &Env, token: Address, identity: Address) {
        e.storage().instance().set(&Key::Token, &token);
        e.storage().instance().set(&Key::Identity, &identity);
    }

    /// Approves the calling wallet as a holder and, if asked, gives it demo shares.
    pub fn join(e: &Env, account: Address, with_shares: bool) {
        account.require_auth();
        let key = Key::Joined(account.clone());
        if e.storage().persistent().has(&key) {
            panic_with_error!(e, PlaygroundError::AlreadyJoined);
        }
        e.storage().persistent().set(&key, &true);
        let me = e.current_contract_address();
        let identity: Address = e.storage().instance().get(&Key::Identity).unwrap();
        ApproverClient::new(e, &identity).approve_holder(&account, &me);
        if with_shares {
            token(e).mint(&account, &STARTING_SHARES, &me);
        }
    }

    /// Sets how much of the calling wallet the "issuer" has frozen.
    pub fn set_freeze(e: &Env, account: Address, amount: i128) {
        account.require_auth();
        if !e.storage().persistent().has(&Key::Joined(account.clone())) {
            panic_with_error!(e, PlaygroundError::NotJoined);
        }
        if amount < 0 {
            panic_with_error!(e, PlaygroundError::InvalidAmount);
        }
        let me = e.current_contract_address();
        let now = token(e).get_frozen_tokens(&account);
        if amount > now {
            token(e).freeze_partial_tokens(&account, &(amount - now), &me);
        } else if amount < now {
            token(e).unfreeze_partial_tokens(&account, &(now - amount), &me);
        }
    }
}

fn token(e: &Env) -> RWATokenClient<'_> {
    RWATokenClient::new(e, &e.storage().instance().get(&Key::Token).unwrap())
}
