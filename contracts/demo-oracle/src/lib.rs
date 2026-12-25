#![no_std]
//! Demo stand-in for the fund's daily price (NAV), with the SEP-40 read interface.
//! One key sets the price. A real fund would publish through a proper oracle.
use interfaces::{Asset, PriceData};
use soroban_sdk::{contract, contractimpl, contracttype, Address, Env};

#[contracttype]
enum Key {
    Admin,
    Decimals,
    Price(Asset),
}

#[contract]
pub struct DemoOracle;

#[contractimpl]
impl DemoOracle {
    pub fn __constructor(e: &Env, admin: Address, decimals: u32) {
        e.storage().instance().set(&Key::Admin, &admin);
        e.storage().instance().set(&Key::Decimals, &decimals);
    }

    pub fn set_price(e: &Env, asset: Asset, price: i128, timestamp: u64) {
        let admin: Address = e.storage().instance().get(&Key::Admin).unwrap();
        admin.require_auth();
        e.storage().persistent().set(&Key::Price(asset), &PriceData { price, timestamp });
    }

    /// Sets the price as of now. The time is not an argument, so a transaction signed a
    /// few seconds ago is still valid when it runs.
    pub fn publish(e: &Env, asset: Asset, price: i128) {
        Self::set_price(e, asset, price, e.ledger().timestamp());
    }

    /// Demo only: anyone can restamp the current price with the ledger's time, so the
    /// public demo keeps working. It cannot change the price.
    pub fn republish(e: &Env, asset: Asset) {
        let key = Key::Price(asset);
        let old: PriceData = e.storage().persistent().get(&key).unwrap();
        let timestamp = e.ledger().timestamp();
        e.storage().persistent().set(&key, &PriceData { price: old.price, timestamp });
    }

    pub fn decimals(e: &Env) -> u32 {
        e.storage().instance().get(&Key::Decimals).unwrap()
    }

    pub fn lastprice(e: &Env, asset: Asset) -> Option<PriceData> {
        e.storage().persistent().get(&Key::Price(asset))
    }
}
