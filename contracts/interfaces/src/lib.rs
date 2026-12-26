#![no_std]
#![doc = include_str!("../README.md")]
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
    /// How many seconds the owner has to react when the agent wants to enforce before
    /// that. Fixed by the owner's signature. 0 means never before that.
    pub notice: u64,
    /// Set while such a notice runs: enforcement is also allowed past this time.
    pub early_after: Option<u64>,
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
        notice: u64,
    ) -> BytesN<32>;
    fn renew(e: Env, owner: Address, token: Address);
    fn give_notice(e: Env, lien_id: BytesN<32>) -> u64;
    fn withdraw_notice(e: Env, lien_id: BytesN<32>);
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

/// Where one token's price comes from. Fixed when the loan contract is deployed.
#[contracttype]
#[derive(Clone)]
pub struct Feed {
    pub token: Address,
    pub oracle: Address,
    pub asset: Asset,
    /// Oldest price accepted, in seconds. A daily fund price needs more than a market.
    pub max_age: u64,
}

/// The loan contract's rules. Fixed when it is deployed, so both sides know them.
#[contracttype]
#[derive(Clone)]
pub struct Config {
    /// Highest debt when a loan starts, as a share of what the pledge is worth. A margin
    /// call ends once the loan is back at this level.
    pub max_ltv_bps: u32,
    /// Above this level the lender may make a margin call.
    pub margin_ltv_bps: u32,
    /// Seconds the borrower has to answer a margin call.
    pub notice: u64,
    /// Extra the lender gets in a default, on top of the debt.
    pub penalty_bps: u32,
    /// If prices stay unavailable this long after the due date, the price from the
    /// start of the loan is used, so a dead oracle cannot trap the lender forever.
    pub price_grace: u64,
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
