#![no_std]
// `fund` takes 8 domain arguments (sponsor/creator/arbiter/token/amount/
// deliverable_hash/dispute_window_secs/splitter); soroban-sdk's
// #[contractimpl]/#[contractclient]/#[contractargs] macros each generate
// their own wrapper item for it outside the `impl` block's span, so the
// allow has to be crate-wide rather than attached to the fn or impl.
#![allow(clippy::too_many_arguments)]

//! # Escrow
//!
//! Holds sponsorship funds in USDC for a sponsor→creator deal. A deal is
//! funded with a deliverable hash and a dispute window; the backend's
//! verifier key attests delivery (an oracle assertion, not proof), which
//! opens the dispute window. If neither party disputes before the window
//! closes, release is permissionless. If disputed, a per-deal arbiter —
//! deliberately a different role from the verifier — resolves the deal by
//! splitting funds or refunding the sponsor.
//!
//! Funds can only ever move to the creator (directly or via the Payment
//! Splitter), back to the sponsor, or split between the two per
//! arbiter resolution.

mod error;
mod event;
mod types;

use creatorpesa_common::{
    bps_amount, initialize_singleton, require_singleton, rotate_singleton, BUMP_AMOUNT,
    BUMP_THRESHOLD,
};
use creatorpesa_splitter::PaymentSplitterClient;
use error::EscrowError;
use soroban_sdk::{contract, contractimpl, token, Address, BytesN, Env};
use types::{DataKey, Deal, DealStatus};

const MAX_BPS: u32 = 10_000;

/// Bounds on a deal's dispute window, enforced in `fund()`. The lower
/// bound keeps the window from being trivially defeated (a 0-second
/// window closes the instant delivery is attested, giving neither party
/// any real chance to dispute); the upper bound keeps
/// `delivery_attested_at + dispute_window_secs` well clear of `u64`
/// overflow regardless of the timestamp it's added to.
const MIN_DISPUTE_WINDOW_SECS: u64 = 3_600; // 1 hour
const MAX_DISPUTE_WINDOW_SECS: u64 = 2_592_000; // 30 days

#[contract]
pub struct Escrow;

#[contractimpl]
impl Escrow {
    /// One-time setup: sets the backend's delivery-attestation key.
    pub fn initialize(env: Env, verifier: Address) -> Result<(), EscrowError> {
        initialize_singleton(
            &env,
            &DataKey::Verifier,
            &verifier,
            EscrowError::AlreadyInitialized,
        )?;
        env.storage().instance().set(&DataKey::NextDealId, &0u64);
        Ok(())
    }

    /// Funds a new deal, locking `amount` of `token` from `sponsor`.
    /// `splitter`, if set, is a Payment Splitter contract the creator's
    /// payout will route through on release.
    pub fn fund(
        env: Env,
        sponsor: Address,
        creator: Address,
        arbiter: Address,
        token: Address,
        amount: i128,
        deliverable_hash: BytesN<32>,
        dispute_window_secs: u64,
        splitter: Option<Address>,
    ) -> Result<u64, EscrowError> {
        sponsor.require_auth();

        if amount <= 0 {
            return Err(EscrowError::InvalidAmount);
        }
        if !(MIN_DISPUTE_WINDOW_SECS..=MAX_DISPUTE_WINDOW_SECS).contains(&dispute_window_secs) {
            return Err(EscrowError::InvalidDisputeWindow);
        }
        let verifier = Self::require_verifier(&env)?;
        if arbiter == sponsor || arbiter == creator || arbiter == verifier {
            return Err(EscrowError::InvalidArbiter);
        }
        if splitter.is_some() {
            // The splitter is where the creator's payout actually lands;
            // let the sponsor alone choose it would let a sponsor redirect
            // a creator's money to an arbitrary contract with no
            // recourse. Requiring the creator's co-signature means they've
            // seen and accepted this specific splitter before any funds
            // move.
            creator.require_auth();
        }

        let deal_id: u64 = env
            .storage()
            .instance()
            .get(&DataKey::NextDealId)
            .unwrap_or(0);
        env.storage()
            .instance()
            .set(&DataKey::NextDealId, &(deal_id + 1));

        let token_client = token::Client::new(&env, &token);
        let contract_address = env.current_contract_address();
        token_client.transfer(&sponsor, &contract_address, &amount);

        let deal = Deal {
            sponsor: sponsor.clone(),
            creator: creator.clone(),
            arbiter,
            token,
            amount,
            deliverable_hash,
            dispute_window_secs,
            status: DealStatus::Funded,
            delivery_attested_at: None,
            splitter,
            created_at: env.ledger().timestamp(),
        };
        Self::write_deal(&env, deal_id, &deal);

        event::DealFunded {
            deal_id,
            sponsor,
            creator,
            amount,
        }
        .publish(&env);
        Ok(deal_id)
    }

    /// Backend attestation that the deliverable was published. Opens the
    /// dispute window; does not itself move funds.
    pub fn attest_delivery(env: Env, deal_id: u64, verifier: Address) -> Result<(), EscrowError> {
        let stored_verifier = Self::require_verifier(&env)?;
        verifier.require_auth();
        if verifier != stored_verifier {
            return Err(EscrowError::NotVerifier);
        }

        let mut deal = Self::read_deal(&env, deal_id)?;
        if deal.status != DealStatus::Funded {
            return Err(EscrowError::InvalidDealStatus);
        }

        let now = env.ledger().timestamp();
        deal.status = DealStatus::DeliveryAttested;
        deal.delivery_attested_at = Some(now);
        Self::write_deal(&env, deal_id, &deal);

        event::DeliveryAttested { deal_id }.publish(&env);
        Ok(())
    }

    /// Sponsor or creator flags a dispute before the window closes.
    pub fn raise_dispute(env: Env, deal_id: u64, caller: Address) -> Result<(), EscrowError> {
        caller.require_auth();

        let mut deal = Self::read_deal(&env, deal_id)?;
        if deal.status != DealStatus::DeliveryAttested {
            return Err(EscrowError::InvalidDealStatus);
        }
        if caller != deal.sponsor && caller != deal.creator {
            return Err(EscrowError::NotSponsorOrCreator);
        }
        if Self::window_closed(&env, &deal)? {
            return Err(EscrowError::DisputeWindowClosed);
        }

        deal.status = DealStatus::Disputed;
        Self::write_deal(&env, deal_id, &deal);

        event::DisputeRaised {
            deal_id,
            by: caller,
        }
        .publish(&env);
        Ok(())
    }

    /// Permissionless: releases full payment to the creator once the
    /// dispute window has closed with no dispute raised.
    pub fn release(env: Env, deal_id: u64) -> Result<(), EscrowError> {
        let mut deal = Self::read_deal(&env, deal_id)?;
        if deal.status != DealStatus::DeliveryAttested {
            return Err(EscrowError::InvalidDealStatus);
        }
        if !Self::window_closed(&env, &deal)? {
            return Err(EscrowError::DisputeWindowActive);
        }

        // Persist the terminal status before making the external call in
        // pay_creator (checks-effects-interactions): even though Soroban's
        // host disallows a contract re-entering itself mid-invocation,
        // writing state before the external call means this function's
        // own guards can't be re-satisfied by anything that call triggers.
        deal.status = DealStatus::Released;
        Self::write_deal(&env, deal_id, &deal);

        Self::pay_creator(&env, &deal, deal.amount);

        event::DealReleased { deal_id }.publish(&env);
        Ok(())
    }

    /// Arbiter-only: resolves a disputed deal by splitting funds between
    /// creator and sponsor per `creator_bps` (0..=10000).
    pub fn resolve_dispute(
        env: Env,
        deal_id: u64,
        arbiter: Address,
        creator_bps: u32,
    ) -> Result<(), EscrowError> {
        arbiter.require_auth();
        let mut deal = Self::read_deal(&env, deal_id)?;
        if arbiter != deal.arbiter {
            return Err(EscrowError::NotArbiter);
        }
        if deal.status != DealStatus::Disputed {
            return Err(EscrowError::InvalidDealStatus);
        }
        if creator_bps > MAX_BPS {
            return Err(EscrowError::InvalidSplitBps);
        }

        let creator_amount = bps_amount(deal.amount, creator_bps).ok_or(EscrowError::Overflow)?;
        let sponsor_amount = deal
            .amount
            .checked_sub(creator_amount)
            .ok_or(EscrowError::Overflow)?;

        // Persist the terminal status before the external call in
        // pay_creator — see the comment in release() for why.
        deal.status = DealStatus::Resolved;
        Self::write_deal(&env, deal_id, &deal);

        if creator_amount > 0 {
            Self::pay_creator(&env, &deal, creator_amount);
        }
        if sponsor_amount > 0 {
            let token_client = token::Client::new(&env, &deal.token);
            token_client.transfer(
                &env.current_contract_address(),
                &deal.sponsor,
                &sponsor_amount,
            );
        }

        event::DealResolved {
            deal_id,
            creator_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// Arbiter-only: returns the full amount to the sponsor.
    pub fn refund(env: Env, deal_id: u64, arbiter: Address) -> Result<(), EscrowError> {
        arbiter.require_auth();
        let mut deal = Self::read_deal(&env, deal_id)?;
        if arbiter != deal.arbiter {
            return Err(EscrowError::NotArbiter);
        }
        if deal.status != DealStatus::Disputed {
            return Err(EscrowError::InvalidDealStatus);
        }

        deal.status = DealStatus::Refunded;
        Self::write_deal(&env, deal_id, &deal);

        let token_client = token::Client::new(&env, &deal.token);
        token_client.transfer(&env.current_contract_address(), &deal.sponsor, &deal.amount);

        event::DealRefunded { deal_id }.publish(&env);
        Ok(())
    }

    /// Public read: full deal record.
    pub fn get_deal(env: Env, deal_id: u64) -> Result<Deal, EscrowError> {
        Self::read_deal(&env, deal_id)
    }

    /// Mutual-agreement resolution path (both sponsor and creator sign
    /// off), distinct from arbiter resolution.
    ///
    /// Deferred to the follow-up pass — needs a decision on how partial
    /// signatures are collected on-chain before it's implemented.
    pub fn resolve_by_agreement(_env: Env, _deal_id: u64, _sponsor: Address, _creator: Address) {
        todo!("mutual-agreement resolution — deferred to follow-up pass, see README Implementation Status")
    }

    /// Rotates the verifier address. `current_verifier` must be the
    /// currently-stored verifier and must sign the call.
    ///
    /// Note this only rotates who can `attest_delivery` — it has no effect
    /// on deals already funded with an `arbiter` set at `fund()` time.
    ///
    /// Single-step, not propose/accept — see `rotate_singleton`'s doc
    /// comment for why, and the risk that implies for a typo'd
    /// `new_verifier`.
    pub fn set_verifier(
        env: Env,
        current_verifier: Address,
        new_verifier: Address,
    ) -> Result<(), EscrowError> {
        rotate_singleton(
            &env,
            &DataKey::Verifier,
            &current_verifier,
            &new_verifier,
            EscrowError::NotInitialized,
            EscrowError::NotVerifier,
        )?;

        event::VerifierRotated {
            previous: current_verifier,
            new: new_verifier,
        }
        .publish(&env);
        Ok(())
    }

    /// Pays `amount` to the deal's creator — directly, or via the
    /// configured Payment Splitter's `distribute`, which is why this
    /// crate path-depends on `creatorpesa-splitter` for its generated
    /// client type.
    fn pay_creator(env: &Env, deal: &Deal, amount: i128) {
        let token_client = token::Client::new(env, &deal.token);
        let contract_address = env.current_contract_address();

        match &deal.splitter {
            Some(splitter_id) => {
                // Approve the splitter as spender for exactly this
                // payout, then let it pull via transfer_from — the
                // splitter never holds a pooled balance, so there's
                // nothing here for an unrelated caller to misdirect. See
                // the design note on PaymentSplitter::distribute.
                token_client.approve(
                    &contract_address,
                    splitter_id,
                    &amount,
                    &(env.ledger().sequence() + 1),
                );
                PaymentSplitterClient::new(env, splitter_id).distribute(
                    &contract_address,
                    &deal.token,
                    &deal.creator,
                    &amount,
                );
            }
            None => {
                token_client.transfer(&contract_address, &deal.creator, &amount);
            }
        }
    }

    fn window_closed(env: &Env, deal: &Deal) -> Result<bool, EscrowError> {
        let attested_at = deal
            .delivery_attested_at
            .ok_or(EscrowError::InvalidDealStatus)?;
        // fund()'s MIN/MAX_DISPUTE_WINDOW_SECS bound already keeps this
        // well clear of overflow; checked_add is defense in depth in case
        // that bound is ever loosened without this line being revisited.
        let closes_at = attested_at
            .checked_add(deal.dispute_window_secs)
            .ok_or(EscrowError::Overflow)?;
        Ok(env.ledger().timestamp() >= closes_at)
    }

    fn require_verifier(env: &Env) -> Result<Address, EscrowError> {
        require_singleton(env, &DataKey::Verifier, EscrowError::NotInitialized)
    }

    /// Reads a Deal and refreshes its persistent-storage TTL on every
    /// read, not just on writes — a deal sitting untouched in `Disputed`
    /// while waiting on a slow arbiter otherwise only has its TTL as
    /// fresh as its last write, and could expire before anyone acts on
    /// it again.
    fn read_deal(env: &Env, deal_id: u64) -> Result<Deal, EscrowError> {
        let key = DataKey::Deal(deal_id);
        let deal = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(EscrowError::DealNotFound)?;
        env.storage()
            .persistent()
            .extend_ttl(&key, BUMP_THRESHOLD, BUMP_AMOUNT);
        Ok(deal)
    }

    fn write_deal(env: &Env, deal_id: u64, deal: &Deal) {
        let key = DataKey::Deal(deal_id);
        env.storage().persistent().set(&key, deal);
        env.storage()
            .persistent()
            .extend_ttl(&key, BUMP_THRESHOLD, BUMP_AMOUNT);
    }
}

#[cfg(test)]
mod test;
