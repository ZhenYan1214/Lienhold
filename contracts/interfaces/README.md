# Build on Lienhold

This crate has the types and clients a lending app needs. The registry keeps the lock and
the record. The app decides when a pledge is released or collected, by being its *agent*.

A whole lender desk, without holding anyone's shares (`cargo test` compiles this code):

```rust
mod desk {
    use interfaces::{EnforcerClient, RegistryClient};
    use soroban_sdk::{contract, contractimpl, Address, BytesN, Env};

    #[contract]
    pub struct Desk;

    #[contractimpl]
    impl Desk {
        /// The holder pledges shares to a bank. They stay in the holder's wallet.
        pub fn open(e: Env, registry: Address, holder: Address, fund: Address, bank: Address, shares: i128, due: u64) -> BytesN<32> {
            holder.require_auth();
            let agent = e.current_contract_address();
            RegistryClient::new(&e, &registry).pledge(&holder, &fund, &bank, &agent, &shares, &due, &0)
        }

        /// The bank got its money back.
        pub fn close(e: Env, registry: Address, pledge: BytesN<32>) {
            let registry = RegistryClient::new(&e, &registry);
            let on_record = registry.get_lien(&pledge).unwrap();
            on_record.secured_party.require_auth();
            registry.release(&pledge, &on_record.amount);
        }

        /// It is past the due date and the bank was not paid.
        pub fn collect(e: Env, registry: Address, enforcer: Address, pledge: BytesN<32>) -> i128 {
            let on_record = RegistryClient::new(&e, &registry).get_lien(&pledge).unwrap();
            on_record.secured_party.require_auth();
            EnforcerClient::new(&e, &enforcer).enforce(&pledge, &on_record.secured_party, &on_record.amount)
        }
    }
}
```

This desk trusts the bank to call `close` once it is paid. The [`loan`](../loan/src/lib.rs)
contract is the full example: cash and pledge in one step, prices, margin calls and default.

Before lending, check three things on the registry:

- `is_protected(token)`: the token really asks this module before every transfer.
- `liens_of(token, holder)`: who is ahead of you. Older pledges are paid first.
- `coverage(pledge)`: what the wallet can really cover now, after freezes and older pledges.

If the pledge can run longer than five months, have the holder call `renew` before then.
The shares stay locked without it, but the enforcer's allowance would end.
