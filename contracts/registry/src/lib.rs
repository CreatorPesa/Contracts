#![no_std]

//! # Creator Registry
//!
//! An on-chain, publicly-readable mapping of platform channel IDs to
//! Stellar wallet addresses. Writable only by the CreatorPesa backend's
//! verifier address, so any wallet, widget, or third party can confirm an
//! address genuinely belongs to a verified channel before paying it —
//! independent of the backend's continued existence.
//!
//! Deliberate scope cut for this pass: no other CreatorPesa contract
//! consults this registry yet (e.g. Escrow does not require `creator` to
//! be a verified channel before `fund()`). That coupling is real future
//! work, deferred to keep this pass focused.

mod error;
mod event;
mod types;

use creatorpesa_common::{
    initialize_singleton, require_singleton, rotate_singleton, BUMP_AMOUNT, BUMP_THRESHOLD,
};
use error::RegistryError;
use soroban_sdk::{contract, contractimpl, Address, Env, String, Symbol};
use types::{CreatorRecord, DataKey};

#[contract]
pub struct CreatorRegistry;

#[contractimpl]
impl CreatorRegistry {
    /// One-time setup: sets the sole address authorized to register
    /// creators.
    pub fn initialize(env: Env, verifier: Address) -> Result<(), RegistryError> {
        initialize_singleton(
            &env,
            &DataKey::Verifier,
            &verifier,
            RegistryError::AlreadyInitialized,
        )
    }

    /// Registers (or re-registers) a channel's wallet. Upsert semantics —
    /// re-registration is allowed so a creator can rotate wallets without
    /// losing their verified channel ID.
    pub fn register_creator(
        env: Env,
        verifier: Address,
        channel_id: String,
        wallet: Address,
        platform: Symbol,
    ) -> Result<(), RegistryError> {
        let stored_verifier = Self::require_verifier(&env)?;
        verifier.require_auth();
        if verifier != stored_verifier {
            return Err(RegistryError::NotVerifier);
        }

        let record = CreatorRecord {
            wallet: wallet.clone(),
            verified_at: env.ledger().timestamp(),
            platform,
        };
        let key = DataKey::Channel(channel_id.clone());
        env.storage().persistent().set(&key, &record);
        env.storage()
            .persistent()
            .extend_ttl(&key, BUMP_THRESHOLD, BUMP_AMOUNT);

        event::CreatorRegistered { channel_id, wallet }.publish(&env);
        Ok(())
    }

    /// Public read: the full record for a channel.
    pub fn get_creator(env: Env, channel_id: String) -> Result<CreatorRecord, RegistryError> {
        env.storage()
            .persistent()
            .get(&DataKey::Channel(channel_id))
            .ok_or(RegistryError::ChannelNotFound)
    }

    /// Public read: whether `wallet` is the currently-registered wallet for
    /// `channel_id`. Returns `false` rather than erroring when the channel
    /// isn't registered at all, since callers typically want a boolean
    /// gate, not a not-found error, for this check.
    pub fn is_verified(env: Env, channel_id: String, wallet: Address) -> bool {
        env.storage()
            .persistent()
            .get::<DataKey, CreatorRecord>(&DataKey::Channel(channel_id))
            .map(|record| record.wallet == wallet)
            .unwrap_or(false)
    }

    /// Rotates the verifier address. `current_verifier` must be the
    /// currently-stored verifier and must sign the call.
    ///
    /// Single-step, not propose/accept — see `rotate_singleton`'s doc
    /// comment for why, and the risk that implies for a typo'd
    /// `new_verifier`.
    pub fn set_verifier(
        env: Env,
        current_verifier: Address,
        new_verifier: Address,
    ) -> Result<(), RegistryError> {
        rotate_singleton(
            &env,
            &DataKey::Verifier,
            &current_verifier,
            &new_verifier,
            RegistryError::NotInitialized,
            RegistryError::NotVerifier,
        )?;

        event::VerifierRotated {
            previous: current_verifier,
            new: new_verifier,
        }
        .publish(&env);
        Ok(())
    }

    fn require_verifier(env: &Env) -> Result<Address, RegistryError> {
        require_singleton(env, &DataKey::Verifier, RegistryError::NotInitialized)
    }
}

#[cfg(test)]
mod test;
