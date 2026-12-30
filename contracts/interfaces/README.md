# Build on Lienhold

This crate has the types and clients a lending app needs. The registry keeps the lock and
the record. The app decides when a pledge is released or collected, by being its *agent*.

A whole lender desk, without holding anyone's shares. This is the real
[`desk`](../desk/src/lib.rs) contract; it runs on testnet next to `loan`, on the same registry:

```rust
use interfaces::{EnforcerClient, RegistryClient};
use soroban_sdk::{contract, contractimpl, symbol_short, Address, BytesN, Env};

#[contract]
pub struct Desk;

#[contractimpl]
impl Desk {
    /// Fixed for good. If callers could name the registry, a fake one could tell this
    /// desk that someone else's pledge is theirs to collect.
    pub fn __constructor(e: Env, registry: Address, enforcer: Address) {
        e.storage().instance().set(&symbol_short!("lienhold"), &(registry, enforcer));
    }

    /// The holder pledges shares to a bank. They stay in the holder's wallet.
    pub fn open(e: Env, holder: Address, fund: Address, bank: Address, shares: i128, due: u64) -> BytesN<32> {
        holder.require_auth();
        let agent = e.current_contract_address();
        lienhold(&e).0.pledge(&holder, &fund, &bank, &agent, &shares, &due, &0)
    }

    /// The bank got its money back.
    pub fn close(e: Env, pledge: BytesN<32>) {
        let (registry, _) = lienhold(&e);
        let on_record = registry.get_lien(&pledge).unwrap();
        on_record.secured_party.require_auth();
        registry.release(&pledge, &on_record.amount);
    }

    /// It is past the due date and the bank was not paid.
    pub fn collect(e: Env, pledge: BytesN<32>) -> i128 {
        let (registry, enforcer) = lienhold(&e);
        let on_record = registry.get_lien(&pledge).unwrap();
        on_record.secured_party.require_auth();
        enforcer.enforce(&pledge, &on_record.secured_party, &on_record.amount)
    }
}

fn lienhold(e: &Env) -> (RegistryClient<'_>, EnforcerClient<'_>) {
    let (registry, enforcer): (Address, Address) = e.storage().instance().get(&symbol_short!("lienhold")).unwrap();
    (RegistryClient::new(e, &registry), EnforcerClient::new(e, &enforcer))
}
```

This desk is for a bank that pays by wire, so it trusts the bank to call `close` once it is
paid. The [`loan`](../loan/src/lib.rs) contract is the full example: cash and pledge in one
step, prices, margin calls and default.

Before lending, check three things on the registry:

- `is_protected(token)`: the token really asks this module before every transfer.
- `liens_of(token, holder)`: who is ahead of you. Older pledges are paid first.
- `coverage(pledge)`: what the wallet can really cover now, after freezes and older pledges.

If the pledge can run longer than five months, have the holder call `renew` before then.
The shares stay locked without it, but the enforcer's allowance would end.
