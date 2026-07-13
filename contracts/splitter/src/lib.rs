#![no_std]

//! # Payment Splitter
//!
//! Stores per-creator split configurations and distributes incoming
//! payments across collaborators atomically. Uses a push-then-fan-out
//! pattern: callers (a fan-tip anchor, or Escrow's `release()`) transfer
//! `amount` of `token` into the splitter's own balance *before* calling
//! `distribute` — the splitter never pulls funds itself.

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

    /// Distributes `amount` of `token` — which the caller must have
    /// already transferred into this contract's own balance — across
    /// `creator`'s configured shares in a single atomic operation.
    ///
    /// Integer-division dust from the bps math is assigned to the last
    /// share so the full `amount` is always accounted for and nothing is
    /// left stuck in the contract.
    pub fn distribute(
        env: Env,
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
                token_client.transfer(&contract_address, &share.recipient, &payout);
            }
            distributed = distributed
                .checked_add(payout)
                .ok_or(SplitterError::Overflow)?;
        }

        event::Distributed {
            creator,
            token,
            amount,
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
    /// to direct (unsplit) payouts.
    ///
    /// Deferred to the follow-up pass — trivial to implement but held back
    /// so this pass stays focused on the configure/distribute happy path.
    pub fn remove_splits(_env: Env, _creator: Address) {
        todo!("remove_splits — deferred to follow-up pass, see README Implementation Status")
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
