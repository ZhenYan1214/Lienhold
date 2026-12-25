#![no_std]
//! Demo only: lets a visitor play the issuer for their own wallet, without anyone
//! sharing an issuer key. It holds the demo token's manager role and can only
//! approve, fund and freeze the wallet that signs the call.
use soroban_sdk::{
    contract, contractclient, contracterror, contractimpl, contracttype, panic_with_error,
    Address, Env,
};
use stellar_tokens::rwa::RWATokenClient;

const UNIT: i128 = 10_000_000;
/// A borrower starts with 1,000,000 fund shares and a little cash for the fee.
pub const BORROWER_SHARES: i128 = 1_000_000 * UNIT;
pub const BORROWER_CASH: i128 = 25_000 * UNIT;
pub const LENDER_CASH: i128 = 2_000_000 * UNIT;

#[contractclient(name = "ApproverClient")]
pub trait Approver {
    fn approve_holder(e: Env, account: Address, operator: Address);
}

#[contractclient(name = "FaucetClient")]
pub trait Faucet {
    fn faucet(e: Env, account: Address, amount: i128);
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
    Cash,
    Joined(Address),
}

#[contract]
pub struct DemoPlayground;

#[contractimpl]
impl DemoPlayground {
    pub fn __constructor(e: &Env, token: Address, identity: Address, cash: Address) {
        e.storage().instance().set(&Key::Token, &token);
        e.storage().instance().set(&Key::Identity, &identity);
        e.storage().instance().set(&Key::Cash, &cash);
    }

    /// Approves the calling wallet as a holder and gives it what its role needs.
    pub fn join(e: &Env, account: Address, borrower: bool) {
        account.require_auth();
        let key = Key::Joined(account.clone());
        if e.storage().persistent().has(&key) {
            panic_with_error!(e, PlaygroundError::AlreadyJoined);
        }
        e.storage().persistent().set(&key, &true);
        let me = e.current_contract_address();
        let identity: Address = e.storage().instance().get(&Key::Identity).unwrap();
        ApproverClient::new(e, &identity).approve_holder(&account, &me);
        if borrower {
            token(e).mint(&account, &BORROWER_SHARES, &me);
        }
        let cash: Address = e.storage().instance().get(&Key::Cash).unwrap();
        FaucetClient::new(e, &cash)
            .faucet(&account, &if borrower { BORROWER_CASH } else { LENDER_CASH });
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
