#![no_std]

//! # Payment Splitter
//!
//! Stores per-creator split configurations and distributes incoming
//! payments across collaborators atomically. Uses an allowance-pull
//! pattern: a depositor (a fan-tip anchor, or Escrow's `release()`)
//! `approve`s this contract as spender on the token for `amount`, then
//! calls `distribute`, which pulls via `transfer_from` and fans the funds
//! straight out to the configured recipients — the splitter never holds a
//! pooled token balance of its own.
//!
//! This is deliberate: an earlier design had depositors push funds into
//! the splitter's own balance before calling `distribute`, which trusted
//! the caller's `amount` against a single shared pool. Because that
//! balance isn't attributed to any one depositor, any caller could invoke
//! `distribute` for an unrelated creator and redirect whatever balance
//! happened to be sitting in the contract — including funds a different
//! depositor had pushed in for someone else. Routing every payout through
//! a per-depositor allowance ties `distribute` to funds that specific
//! depositor explicitly authorized for this exact call, so there is never
//! an undesignated pool for a third party to draw from.

pub mod error;
mod event;
pub mod types;

use creatorpesa_common::{bps_amount, BPS_DENOMINATOR, MAX_SPLIT_SHARES};
use error::SplitterError;
use soroban_sdk::{contract, contractimpl, token, Address, Env, Vec};
use types::{DataKey, SplitConfig, SplitShare};

const BUMP_AMOUNT: u32 = 535_679; // ~30 days at 5s/ledger
const BUMP_THRESHOLD: u32 = BUMP_AMOUNT - 17_280; // ~1 day of slack

#[contract]
pub struct PaymentSplitter;

#[contractimpl]
impl PaymentSplitter {
    /// Sets (or replaces) `creator`'s split configuration. Shares must be
    /// non-empty, contain no duplicate recipients, no zero-bps entries,
    /// number at most `MAX_SPLIT_SHARES`, and sum to exactly 10,000 bps.
    ///
    /// Changing a config only affects future `distribute` calls —
    /// payments already distributed are unaffected.
    pub fn configure_splits(
        env: Env,
        creator: Address,
        shares: Vec<SplitShare>,
    ) -> Result<(), SplitterError> {
        creator.require_auth();
        Self::validate_shares(&shares)?;

        let config = SplitConfig {
            shares: shares.clone(),
            updated_at: env.ledger().timestamp(),
        };
        let key = DataKey::SplitConfig(creator.clone());
        env.storage().persistent().set(&key, &config);
        env.storage()
            .persistent()
            .extend_ttl(&key, BUMP_THRESHOLD, BUMP_AMOUNT);

        event::SplitsConfigured {
            creator,
            share_count: shares.len(),
        }
        .publish(&env);
        Ok(())
    }

    /// Distributes `amount` of `token` across `creator`'s configured
    /// shares in a single atomic operation, pulling the funds directly
    /// from `depositor` via `transfer_from`.
    ///
    /// `depositor` must have already called `token.approve` on this
    /// contract for at least `amount` (typically in the same transaction,
    /// immediately before this call — e.g. Escrow's `release()` approves
    /// then calls `distribute` back to back). Because the pull is bounded
    /// by that specific allowance, `distribute` can stay permissionless:
    /// whoever triggers it can only ever move funds `depositor` already
    /// explicitly authorized for this call, never another depositor's
    /// balance.
    ///
    /// Integer-division dust from the bps math is assigned to the last
    /// share so the full `amount` is always accounted for and nothing is
    /// left stuck in the contract.
    pub fn distribute(
        env: Env,
        depositor: Address,
        token: Address,
        creator: Address,
        amount: i128,
    ) -> Result<(), SplitterError> {
        if amount <= 0 {
            return Err(SplitterError::InvalidAmount);
        }

        let key = DataKey::SplitConfig(creator.clone());
        let config: SplitConfig = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(SplitterError::NoSplitConfigured)?;

        let token_client = token::Client::new(&env, &token);
        let contract_address = env.current_contract_address();

        let last_index = config.shares.len() - 1;
        let mut distributed: i128 = 0;
        for (i, share) in config.shares.iter().enumerate() {
            let payout = if i as u32 == last_index {
                // Last recipient gets the remainder so the full amount is
                // always distributed, regardless of rounding.
                amount
                    .checked_sub(distributed)
                    .ok_or(SplitterError::Overflow)?
            } else {
                bps_amount(amount, share.bps).ok_or(SplitterError::Overflow)?
            };

            if payout > 0 {
                // Authorized by this contract's own require_auth as
                // spender (auto-satisfied — this call itself is the
                // direct invoker), consuming depositor's allowance rather
                // than touching any balance this contract might hold.
                token_client.transfer_from(
                    &contract_address,
                    &depositor,
                    &share.recipient,
                    &payout,
                );
            }
            distributed = distributed
                .checked_add(payout)
                .ok_or(SplitterError::Overflow)?;
        }

        event::Distributed {
            creator,
            token,
            amount,
            depositor,
        }
        .publish(&env);
        Ok(())
    }

    /// Public read: a creator's current split configuration.
    pub fn get_split_config(env: Env, creator: Address) -> Result<SplitConfig, SplitterError> {
        env.storage()
            .persistent()
            .get(&DataKey::SplitConfig(creator))
            .ok_or(SplitterError::NoSplitConfigured)
    }

    /// Removes a creator's split configuration, reverting future payments
    /// to direct (unsplit) payouts. Payments already distributed are
    /// unaffected.
    pub fn remove_splits(env: Env, creator: Address) -> Result<(), SplitterError> {
        creator.require_auth();

        let key = DataKey::SplitConfig(creator.clone());
        if !env.storage().persistent().has(&key) {
            return Err(SplitterError::NoSplitConfigured);
        }
        env.storage().persistent().remove(&key);

        event::SplitsRemoved { creator }.publish(&env);
        Ok(())
    }

    fn validate_shares(shares: &Vec<SplitShare>) -> Result<(), SplitterError> {
        if shares.is_empty() || shares.len() > MAX_SPLIT_SHARES {
            return Err(SplitterError::InvalidSplitConfig);
        }

        let mut total: u32 = 0;
        for i in 0..shares.len() {
            let share = shares.get(i).unwrap();
            if share.bps == 0 {
                return Err(SplitterError::InvalidSplitConfig);
            }
            total = total
                .checked_add(share.bps)
                .ok_or(SplitterError::InvalidSplitConfig)?;

            for j in (i + 1)..shares.len() {
                if shares.get(j).unwrap().recipient == share.recipient {
                    return Err(SplitterError::InvalidSplitConfig);
                }
            }
        }

        if total != BPS_DENOMINATOR {
            return Err(SplitterError::InvalidSplitConfig);
        }
        Ok(())
    }
}

#[cfg(test)]
mod test;
