#![no_std]
//! Test dollars for the demo. Anyone can mint them to their own wallet, so they are
//! worth nothing. A real loan would use USDC or a bank's stablecoin.
use soroban_sdk::{contract, contractimpl, Address, Env, MuxedAddress, String};
use stellar_tokens::fungible::{Base, FungibleToken};

#[contract]
pub struct DemoCash;

#[contractimpl]
impl DemoCash {
    pub fn __constructor(e: &Env) {
        let name = String::from_str(e, "Test Dollar");
        Base::set_metadata(e, 7, name, String::from_str(e, "tUSD"));
    }

    pub fn faucet(e: &Env, account: Address, amount: i128) {
        account.require_auth();
        Base::mint(e, &account, amount);
    }
}

#[contractimpl(contracttrait)]
impl FungibleToken for DemoCash {
    type ContractType = Base;
}
