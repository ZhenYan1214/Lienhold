#![no_std]
//! Pledge registry: a compliance module for OpenZeppelin's Stellar RWA token.
//!
//! The token's own partial freeze stores one number per wallet and does not say
//! who the freeze is for. This module records each pledge separately and rejects
//! any holder transfer or burn that would dip into pledged tokens.
//!
//! The registry never moves tokens. It is on the call stack while the token runs
//! its compliance hooks, and Soroban forbids re-entry, so enforcement lives in
//! the separate `enforcer` contract.
use interfaces::Lien;
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, xdr::ToXdr, Address, BytesN, Env, String, Symbol, Vec,
};
use stellar_access::access_control::{self as access_control, AccessControl};
use stellar_macros::only_admin;
use stellar_tokens::rwa::{
    compliance::{
        modules::{
            storage::{self as module_storage, ComplianceModuleStorageKey},
            ComplianceModule,
        },
        AccountSnapshot, ComplianceClient, ComplianceHook, TransferKind,
    },
    RWATokenClient,
};

const DAY: u32 = 17_280;
const TTL_EXTEND: u32 = 90 * DAY;
const TTL_THRESHOLD: u32 = TTL_EXTEND - DAY;
/// Upper bound on concurrent pledges per wallet and token, to keep hooks cheap.
pub const MAX_LIENS: u32 = 20;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PledgeError {
    InvalidAmount = 1,
    TokenNotProtected = 2,
    InsufficientFreeBalance = 3,
    LienNotFound = 4,
    NotYetEnforceable = 5,
    TooManyLiens = 6,
    TokensPledged = 7,
    NothingToEnforce = 8,
    EnforcerAlreadySet = 9,
    EnforcerNotSet = 10,
    OwnerFrozen = 11,
    InvalidParty = 12,
    NoEarlyEnforcement = 13,
}

#[contracttype]
enum Key {
    Enforcer,
    /// How many pledges (token, owner) ever made. Kept per wallet, so that pledges by
    /// different wallets never touch the same entry and can run in the same ledger.
    Count(Address, Address),
    Lien(BytesN<32>),
    /// Lien ids for (token, owner), oldest first. Oldest has priority.
    Index(Address, Address),
    Total(Address, Address),
}

#[contractevent]
pub struct Pledged {
    #[topic]
    pub token: Address,
    #[topic]
    pub owner: Address,
    #[topic]
    pub secured_party: Address,
    pub agent: Address,
    pub lien_id: BytesN<32>,
    pub amount: i128,
    pub enforceable_after: u64,
    pub notice: u64,
}

#[contractevent]
pub struct Released {
    #[topic]
    pub lien_id: BytesN<32>,
    pub amount: i128,
}

#[contractevent]
pub struct Enforced {
    #[topic]
    pub lien_id: BytesN<32>,
    pub amount: i128,
}

/// The agent wants to enforce early. The owner has until `early_after` to react.
#[contractevent]
pub struct NoticeGiven {
    #[topic]
    pub lien_id: BytesN<32>,
    pub early_after: u64,
}

#[contractevent]
pub struct NoticeWithdrawn {
    #[topic]
    pub lien_id: BytesN<32>,
}

/// The issuer force-moved tokens that were pledged. Lenders should watch this.
#[contractevent]
pub struct Impaired {
    #[topic]
    pub token: Address,
    #[topic]
    pub owner: Address,
    pub pledged: i128,
    pub balance_left: i128,
}

/// Wallet recovery moved the pledges to the holder's new wallet.
#[contractevent]
pub struct Migrated {
    #[topic]
    pub token: Address,
    #[topic]
    pub old_owner: Address,
    #[topic]
    pub new_owner: Address,
}

#[contract]
pub struct PledgeRegistry;

#[contractimpl]
impl PledgeRegistry {
    pub fn __constructor(e: &Env, admin: Address) {
        access_control::set_admin(e, &admin);
    }

    /// Links the enforcer. Can be done once, so the admin cannot swap it later.
    #[only_admin]
    pub fn set_enforcer(e: &Env, enforcer: Address) {
        if e.storage().instance().has(&Key::Enforcer) {
            panic_with_error!(e, PledgeError::EnforcerAlreadySet);
        }
        e.storage().instance().set(&Key::Enforcer, &enforcer);
    }

    /// Pledges `amount` of `owner`'s tokens to `secured_party`. Signed by the owner.
    ///
    /// The same signature lets the enforcer spend what is pledged, so a default can be
    /// settled without the issuer giving anyone its forced-transfer power. The enforcer
    /// still moves nothing unless the pledge is due and the agent asks.
    ///
    /// `notice` is how many seconds the owner gets if the agent wants to enforce before
    /// `enforceable_after`, for example after a margin call. 0 rules that out.
    pub fn pledge(
        e: &Env,
        owner: Address,
        token: Address,
        secured_party: Address,
        agent: Address,
        amount: i128,
        enforceable_after: u64,
        notice: u64,
    ) -> BytesN<32> {
        owner.require_auth();
        if amount <= 0 {
            panic_with_error!(e, PledgeError::InvalidAmount);
        }
        if secured_party == owner || agent == owner {
            panic_with_error!(e, PledgeError::InvalidParty);
        }
        if !Self::is_protected(e, token.clone()) {
            panic_with_error!(e, PledgeError::TokenNotProtected);
        }
        let rwa = RWATokenClient::new(e, &token);
        if rwa.is_frozen(&owner) {
            panic_with_error!(e, PledgeError::OwnerFrozen);
        }
        let total = total(e, &token, &owner);
        let balance = TokenClient::new(e, &token).balance(&owner);
        if balance - rwa.get_frozen_tokens(&owner) - total < amount {
            panic_with_error!(e, PledgeError::InsufficientFreeBalance);
        }
        let mut ids = index(e, &token, &owner);
        if ids.len() >= MAX_LIENS {
            panic_with_error!(e, PledgeError::TooManyLiens);
        }

        let count_key = Key::Count(token.clone(), owner.clone());
        let count: u32 = e.storage().persistent().get(&count_key).unwrap_or(0);
        save(e, &count_key, &(count + 1));
        let seed = (token.clone(), owner.clone(), count).to_xdr(e);
        let id: BytesN<32> = e.crypto().sha256(&seed).into();
        e.storage().instance().extend_ttl(TTL_THRESHOLD, TTL_EXTEND);
        ids.push_back(id.clone());
        save(e, &Key::Index(token.clone(), owner.clone()), &ids);
        save(e, &Key::Total(token.clone(), owner.clone()), &(total + amount));
        let lien = Lien {
            id: id.clone(),
            token: token.clone(),
            owner: owner.clone(),
            secured_party: secured_party.clone(),
            agent: agent.clone(),
            amount,
            pledged_at: e.ledger().timestamp(),
            enforceable_after,
            notice,
            early_after: None,
        };
        save(e, &Key::Lien(id.clone()), &lien);
        allow_enforcer(e, &token, &owner, total + amount);
        let lien_id = id.clone();
        Pledged { token, owner, secured_party, agent, lien_id, amount, enforceable_after, notice }
            .publish(e);
        id
    }

    /// Signs the enforcer's allowance again for everything `owner` has pledged. Needed when
    /// a pledge outlives the allowance (it lasts at least five months), or after a wallet
    /// recovery, which moves the pledges but not the allowance. Signed by the owner.
    pub fn renew(e: &Env, owner: Address, token: Address) {
        owner.require_auth();
        let total = total(e, &token, &owner);
        if total == 0 {
            panic_with_error!(e, PledgeError::NothingToEnforce);
        }
        allow_enforcer(e, &token, &owner, total);
    }

    /// Starts the notice the owner agreed to. Once it has run out, the pledge can be
    /// enforced early. Signed by the agent. Asking again does not restart or shorten it.
    pub fn give_notice(e: &Env, lien_id: BytesN<32>) -> u64 {
        let mut lien = load(e, &lien_id);
        lien.agent.require_auth();
        if lien.notice == 0 {
            panic_with_error!(e, PledgeError::NoEarlyEnforcement);
        }
        if let Some(running) = lien.early_after {
            return running;
        }
        let early_after = e.ledger().timestamp().saturating_add(lien.notice);
        lien.early_after = Some(early_after);
        save(e, &Key::Lien(lien_id.clone()), &lien);
        NoticeGiven { lien_id, early_after }.publish(e);
        early_after
    }

    /// Calls the notice off. A later one starts from the beginning. Signed by the agent.
    pub fn withdraw_notice(e: &Env, lien_id: BytesN<32>) {
        let mut lien = load(e, &lien_id);
        lien.agent.require_auth();
        lien.early_after = None;
        save(e, &Key::Lien(lien_id.clone()), &lien);
        NoticeWithdrawn { lien_id }.publish(e);
    }

    /// Frees all or part of a pledge. Signed by the agent.
    pub fn release(e: &Env, lien_id: BytesN<32>, amount: i128) {
        let lien = load(e, &lien_id);
        lien.agent.require_auth();
        if amount <= 0 || amount > lien.amount {
            panic_with_error!(e, PledgeError::InvalidAmount);
        }
        reduce(e, &lien, amount);
        Released { lien_id, amount }.publish(e);
    }

    /// Takes up to `amount` of a due pledge off the books and returns how much. It can
    /// be less if the issuer froze or seized part of the wallet.
    /// Only the enforcer can call this, right before it moves the tokens.
    pub fn consume(e: &Env, lien_id: BytesN<32>, amount: i128) -> i128 {
        let enforcer: Address = e
            .storage()
            .instance()
            .get(&Key::Enforcer)
            .unwrap_or_else(|| panic_with_error!(e, PledgeError::EnforcerNotSet));
        enforcer.require_auth();
        if amount <= 0 {
            panic_with_error!(e, PledgeError::InvalidAmount);
        }
        let lien = load(e, &lien_id);
        let now = e.ledger().timestamp();
        if now <= lien.enforceable_after && !lien.early_after.is_some_and(|t| now > t) {
            panic_with_error!(e, PledgeError::NotYetEnforceable);
        }
        if RWATokenClient::new(e, &lien.token).is_frozen(&lien.owner) {
            panic_with_error!(e, PledgeError::OwnerFrozen);
        }
        let amount = coverage(e, &lien).min(amount);
        if amount <= 0 {
            panic_with_error!(e, PledgeError::NothingToEnforce);
        }
        reduce(e, &lien, amount);
        Enforced { lien_id, amount }.publish(e);
        amount
    }

    pub fn get_lien(e: &Env, lien_id: BytesN<32>) -> Option<Lien> {
        e.storage().persistent().get(&Key::Lien(lien_id))
    }

    pub fn liens_of(e: &Env, token: Address, owner: Address) -> Vec<Lien> {
        let mut out = Vec::new(e);
        for id in index(e, &token, &owner).iter() {
            out.push_back(load(e, &id));
        }
        out
    }

    pub fn pledged(e: &Env, token: Address, owner: Address) -> i128 {
        total(e, &token, &owner)
    }

    /// How much of the pledge the wallet can really cover now, after tokens frozen
    /// by the issuer and older pledges.
    pub fn coverage(e: &Env, lien_id: BytesN<32>) -> i128 {
        coverage(e, &load(e, &lien_id))
    }

    /// True only if the token really calls this module on transfers and burns.
    /// Lenders should check it: an unregistered module locks nothing.
    pub fn is_protected(e: &Env, token: Address) -> bool {
        let key = ComplianceModuleStorageKey::Compliance(token.clone());
        let Some(bound) = e.storage().persistent().get::<_, Address>(&key) else {
            return false;
        };
        if RWATokenClient::new(e, &token).compliance() != bound {
            return false;
        }
        let compliance = ComplianceClient::new(e, &bound);
        let me = e.current_contract_address();
        compliance.is_module_registered(&ComplianceHook::Transferred, &me)
            && compliance.is_module_registered(&ComplianceHook::Destroyed, &me)
    }
}

#[contractimpl(contracttrait)]
impl AccessControl for PledgeRegistry {}

#[contractimpl(contracttrait)]
impl ComplianceModule for PledgeRegistry {
    fn on_transfer(
        e: &Env,
        from: AccountSnapshot,
        to: AccountSnapshot,
        amount: i128,
        kind: TransferKind,
        token: Address,
    ) {
        module_storage::get_compliance_address(e, &token).require_auth();
        let pledged = total(e, &token, &from.address);
        if pledged == 0 {
            return;
        }
        let enforcer: Option<Address> = e.storage().instance().get(&Key::Enforcer);
        match kind {
            // `consume` already checked this one and took it off the books.
            TransferKind::Delegated(spender) if Some(&spender) == enforcer.as_ref() => {}
            TransferKind::Standard | TransferKind::Delegated(_) => {
                if from.balance - from.frozen - pledged < amount {
                    panic_with_error!(e, PledgeError::TokensPledged);
                }
            }
            // The issuer keeps its legal power to seize. The claim stays on the books
            // and the loss is made visible instead of being hidden.
            // A forced move to the same wallet takes nothing out.
            TransferKind::Forced if from.address == to.address => {}
            TransferKind::Forced => {
                let left = from.balance - amount;
                if left < pledged {
                    Impaired { token, owner: from.address, pledged, balance_left: left }
                        .publish(e);
                }
            }
            TransferKind::Recovery => migrate(e, &token, &from.address, &to.address),
        }
    }

    fn on_created(e: &Env, _to: AccountSnapshot, _amount: i128, token: Address) {
        module_storage::get_compliance_address(e, &token).require_auth();
    }

    fn on_destroyed(e: &Env, from: AccountSnapshot, amount: i128, token: Address) {
        module_storage::get_compliance_address(e, &token).require_auth();
        let pledged = total(e, &token, &from.address);
        if pledged > 0 && from.balance - pledged < amount {
            panic_with_error!(e, PledgeError::TokensPledged);
        }
    }

    fn name(e: &Env) -> String {
        String::from_str(e, "PledgeRegistryModule")
    }

    #[only_admin]
    fn set_compliance_address(e: &Env, token: Address, compliance: Address, _operator: Address) {
        module_storage::set_compliance_address(e, &token, &compliance);
    }
}

fn save<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(e: &Env, key: &Key, value: &V) {
    e.storage().persistent().set(key, value);
    e.storage().persistent().extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND);
}

/// Lets the enforcer spend what `owner` has pledged, for as long as the network allows.
fn allow_enforcer(e: &Env, token: &Address, owner: &Address, pledged: i128) {
    if let Some(enforcer) = e.storage().instance().get::<_, Address>(&Key::Enforcer) {
        // The holder signs this number, so it must be the same when the transaction is
        // built and when it runs a few ledgers later. It changes only every 30 days.
        let step = 30 * DAY;
        let until = e.ledger().max_live_until_ledger() / step * step;
        TokenClient::new(e, token).approve(owner, &enforcer, &pledged, &until);
    }
}

fn load(e: &Env, id: &BytesN<32>) -> Lien {
    e.storage()
        .persistent()
        .get(&Key::Lien(id.clone()))
        .unwrap_or_else(|| panic_with_error!(e, PledgeError::LienNotFound))
}

fn index(e: &Env, token: &Address, owner: &Address) -> Vec<BytesN<32>> {
    e.storage()
        .persistent()
        .get(&Key::Index(token.clone(), owner.clone()))
        .unwrap_or_else(|| Vec::new(e))
}

fn total(e: &Env, token: &Address, owner: &Address) -> i128 {
    e.storage().persistent().get(&Key::Total(token.clone(), owner.clone())).unwrap_or(0)
}

fn coverage(e: &Env, lien: &Lien) -> i128 {
    let balance = TokenClient::new(e, &lien.token).balance(&lien.owner);
    let frozen = RWATokenClient::new(e, &lien.token).get_frozen_tokens(&lien.owner);
    let mut left = balance - frozen;
    for id in index(e, &lien.token, &lien.owner).iter() {
        if id == lien.id {
            break;
        }
        left -= load(e, &id).amount;
    }
    left.clamp(0, lien.amount)
}

fn reduce(e: &Env, lien: &Lien, amount: i128) {
    let total_key = Key::Total(lien.token.clone(), lien.owner.clone());
    save(e, &total_key, &(total(e, &lien.token, &lien.owner) - amount));
    if amount == lien.amount {
        e.storage().persistent().remove(&Key::Lien(lien.id.clone()));
        let mut ids = index(e, &lien.token, &lien.owner);
        if let Some(i) = ids.first_index_of(&lien.id) {
            ids.remove(i);
        }
        save(e, &Key::Index(lien.token.clone(), lien.owner.clone()), &ids);
    } else {
        let mut rest = lien.clone();
        rest.amount -= amount;
        save(e, &Key::Lien(lien.id.clone()), &rest);
    }
}

fn migrate(e: &Env, token: &Address, old: &Address, new: &Address) {
    if old == new {
        return;
    }
    // Both lists are oldest first. Merge them so that priority does not change.
    let mut staying = index(e, token, new);
    let mut ids = Vec::new(e);
    for id in index(e, token, old).iter() {
        let mut lien = load(e, &id);
        while let Some(first) = staying.first() {
            if load(e, &first).pledged_at > lien.pledged_at {
                break;
            }
            ids.push_back(first);
            staying.remove(0);
        }
        lien.owner = new.clone();
        save(e, &Key::Lien(id.clone()), &lien);
        ids.push_back(id);
    }
    ids.append(&staying);
    let sum = total(e, token, old) + total(e, token, new);
    save(e, &Key::Index(token.clone(), new.clone()), &ids);
    save(e, &Key::Total(token.clone(), new.clone()), &sum);
    e.storage().persistent().remove(&Key::Index(token.clone(), old.clone()));
    e.storage().persistent().remove(&Key::Total(token.clone(), old.clone()));
    Migrated { token: token.clone(), old_owner: old.clone(), new_owner: new.clone() }.publish(e);
}
