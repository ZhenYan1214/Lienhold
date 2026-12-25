#![no_std]
//! Demo stand-in for the issuer's identity check: a plain allowlist.
//! A real issuer would use OpenZeppelin's claim-based identity verifier.
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, Address, Env,
};
use stellar_tokens::rwa::identity_verification::IdentityVerifier;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum DemoIdentityError {
    NotApproved = 1,
    Unsupported = 2,
    NotApprover = 3,
}

#[contracttype]
enum Key {
    Admin,
    Approver(Address),
    Approved(Address),
    Recovery(Address),
}

#[contract]
pub struct DemoIdentity;

#[contractimpl]
impl DemoIdentity {
    pub fn __constructor(e: &Env, admin: Address) {
        e.storage().instance().set(&Key::Admin, &admin);
    }

    /// Lets another address approve holders. Used for the demo playground.
    pub fn add_approver(e: &Env, approver: Address) {
        admin(e).require_auth();
        e.storage().persistent().set(&Key::Approver(approver), &true);
    }

    pub fn approve_holder(e: &Env, account: Address, operator: Address) {
        operator.require_auth();
        if operator != admin(e)
            && !e.storage().persistent().has(&Key::Approver(operator.clone()))
        {
            panic_with_error!(e, DemoIdentityError::NotApprover);
        }
        e.storage().persistent().set(&Key::Approved(account), &true);
    }

    pub fn set_recovery(e: &Env, old: Address, new: Address) {
        admin(e).require_auth();
        e.storage().persistent().set(&Key::Recovery(old), &new);
    }
}

fn admin(e: &Env) -> Address {
    e.storage().instance().get(&Key::Admin).unwrap()
}

#[contractimpl(contracttrait)]
impl IdentityVerifier for DemoIdentity {
    fn verify_identity(e: &Env, account: &Address) {
        if !e.storage().persistent().has(&Key::Approved(account.clone())) {
            panic_with_error!(e, DemoIdentityError::NotApproved);
        }
    }

    fn recovery_target(e: &Env, old_account: &Address) -> Option<Address> {
        e.storage().persistent().get(&Key::Recovery(old_account.clone()))
    }

    fn set_claim_topics_and_issuers(e: &Env, _claims: Address, _operator: Address) {
        panic_with_error!(e, DemoIdentityError::Unsupported);
    }

    fn claim_topics_and_issuers(e: &Env) -> Address {
        panic_with_error!(e, DemoIdentityError::Unsupported);
    }
}
