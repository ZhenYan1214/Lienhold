#![no_std]
//! Types and clients shared by the contracts in this workspace.
use soroban_sdk::{contractclient, contracttype, Address, BytesN, Env, Symbol, Vec};

/// One pledge over part of a holder's balance. The tokens stay in the holder's wallet.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lien {
    pub id: BytesN<32>,
    pub token: Address,
    pub owner: Address,
    /// Who the pledge is for, such as the bank that lent the money.
    pub secured_party: Address,
    /// Who may release or enforce it: the secured party itself, or a contract that acts
    /// for it by fixed rules, such as a loan app.
    pub agent: Address,
    pub amount: i128,
    /// When it was made (unix seconds). Earlier pledges are paid first.
    pub pledged_at: u64,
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
        agent: Address,
        amount: i128,
        enforceable_after: u64,
    ) -> BytesN<32>;
    fn release(e: Env, lien_id: BytesN<32>, amount: i128);
    fn consume(e: Env, lien_id: BytesN<32>, amount: i128) -> i128;
    fn get_lien(e: Env, lien_id: BytesN<32>) -> Option<Lien>;
    fn liens_of(e: Env, token: Address, owner: Address) -> Vec<Lien>;
    fn pledged(e: Env, token: Address, owner: Address) -> i128;
    fn coverage(e: Env, lien_id: BytesN<32>) -> i128;
    fn is_protected(e: Env, token: Address) -> bool;
}

#[contractclient(name = "EnforcerClient")]
pub trait Enforcer {
    fn enforce(e: Env, lien_id: BytesN<32>, to: Address, amount: i128) -> i128;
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
