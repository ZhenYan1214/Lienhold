#![no_std]
//! Types and clients shared by the contracts in this workspace.
use soroban_sdk::{contractclient, contracttype, Address, Env, Symbol, Vec};

/// One pledge over part of a holder's balance. The tokens stay in the holder's wallet.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lien {
    pub id: u64,
    pub token: Address,
    pub owner: Address,
    /// Who the pledge is for. Only this address can release or enforce it.
    pub secured_party: Address,
    pub amount: i128,
    /// Enforcement is refused until the ledger time is past this (unix seconds).
    pub enforceable_after: u64,
}

#[contractclient(name = "RegistryClient")]
pub trait Registry {
    fn pledge(
        e: Env,
        owner: Address,
        token: Address,
        secured_party: Address,
        amount: i128,
        enforceable_after: u64,
    ) -> u64;
    fn release(e: Env, lien_id: u64, amount: i128);
    fn consume(e: Env, lien_id: u64, amount: i128) -> i128;
    fn get_lien(e: Env, lien_id: u64) -> Option<Lien>;
    fn liens_of(e: Env, token: Address, owner: Address) -> Vec<Lien>;
    fn pledged(e: Env, token: Address, owner: Address) -> i128;
    fn coverage(e: Env, lien_id: u64) -> i128;
    fn is_protected(e: Env, token: Address) -> bool;
}

#[contractclient(name = "EnforcerClient")]
pub trait Enforcer {
    fn enforce(e: Env, lien_id: u64, to: Address, amount: i128) -> i128;
}

/// SEP-40 asset identifier.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Asset {
    Stellar(Address),
    Other(Symbol),
}

/// SEP-40 price record.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

/// The two SEP-40 functions a lender app needs. Reflector and others serve them.
#[contractclient(name = "PriceFeedClient")]
pub trait PriceFeed {
    fn decimals(e: Env) -> u32;
    fn lastprice(e: Env, asset: Asset) -> Option<PriceData>;
}
