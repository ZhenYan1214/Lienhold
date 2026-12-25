//! Prices and the default payout, computed in 256 bits so large balances cannot
//! overflow. All rounding favours the debt by at most one token unit.
use interfaces::{Asset, PriceFeedClient};
use soroban_sdk::{contracttype, token::TokenClient, Address, Env, I256};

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

/// Prices of both sides. `*_scale` is token decimals plus oracle decimals.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Quote {
    pub collateral_price: i128,
    pub collateral_scale: u32,
    pub cash_price: i128,
    pub cash_scale: u32,
}

const BPS: i128 = 10_000;
/// A price may be this many seconds ahead of the ledger clock, no more.
const MAX_AHEAD: u64 = 60;
const MAX_DECIMALS: u32 = 18;

/// A fresh, positive price with its scale, or None if anything is wrong.
pub fn read(e: &Env, feed: &Feed) -> Option<(i128, u32)> {
    let oracle = PriceFeedClient::new(e, &feed.oracle);
    let Ok(Ok(Some(p))) = oracle.try_lastprice(&feed.asset) else { return None };
    let Ok(Ok(oracle_decimals)) = oracle.try_decimals() else { return None };
    let token_decimals = TokenClient::new(e, &feed.token).decimals();
    let now = e.ledger().timestamp();
    let ok = p.price > 0
        && p.timestamp <= now + MAX_AHEAD
        && now.saturating_sub(p.timestamp) <= feed.max_age
        && oracle_decimals <= MAX_DECIMALS
        && token_decimals <= MAX_DECIMALS;
    ok.then_some((p.price, oracle_decimals + token_decimals))
}

// Only the difference between the two scales matters, so the shared part is dropped.
impl Quote {
    fn debt_side(&self, e: &Env, debt: i128) -> I256 {
        big(e, debt).mul(&big(e, self.cash_price)).mul(&pow10(e, self.collateral_scale.saturating_sub(self.cash_scale)))
    }

    fn collateral_side(&self, e: &Env) -> I256 {
        big(e, self.collateral_price).mul(&pow10(e, self.cash_scale.saturating_sub(self.collateral_scale)))
    }

    /// Collateral units worth `debt` plus `penalty_bps`, rounded up.
    pub fn shares_for(&self, e: &Env, debt: i128, penalty_bps: u32) -> i128 {
        let top = self.debt_side(e, debt).mul(&big(e, BPS + penalty_bps as i128));
        let bottom = self.collateral_side(e).mul(&big(e, BPS));
        let up = top.add(&bottom).sub(&big(e, 1)).div(&bottom);
        up.to_i128().unwrap_or(i128::MAX)
    }

    /// True if `debt` is within `max_ltv_bps` of what `amount` collateral is worth.
    pub fn covers(&self, e: &Env, amount: i128, debt: i128, max_ltv_bps: u32) -> bool {
        self.debt_side(e, debt).mul(&big(e, BPS))
            <= self.collateral_side(e).mul(&big(e, amount)).mul(&big(e, max_ltv_bps as i128))
    }
}

fn big(e: &Env, x: i128) -> I256 {
    I256::from_i128(e, x)
}

fn pow10(e: &Env, n: u32) -> I256 {
    big(e, 10).pow(n)
}

/// The part of `debt` still owed after `paid` of `full` shares, rounded up.
pub fn unpaid(e: &Env, debt: i128, paid: i128, full: i128) -> i128 {
    let full = big(e, full);
    let top = big(e, debt).mul(&full.sub(&big(e, paid)));
    top.add(&full).sub(&big(e, 1)).div(&full).to_i128().unwrap_or(debt)
}
