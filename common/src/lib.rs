#![no_std]

//! Shared, domain-agnostic helpers used by more than one CreatorPesa contract.
//!
//! Deliberately thin: error and event types stay per-contract because
//! Escrow, Splitter, and Registry have genuinely distinct failure and
//! auditing surfaces (see each contract's `error.rs` / `event.rs`).

use soroban_sdk::{Address, Env, IntoVal, Val};

/// Denominator basis-point splits are expressed against (100.00%).
pub const BPS_DENOMINATOR: u32 = 10_000;

/// Upper bound on the number of recipients in a single split configuration,
/// chosen to keep `distribute()`'s loop well within the Soroban CPU budget.
pub const MAX_SPLIT_SHARES: u32 = 10;

/// TTL bump applied to storage entries so routine contract activity keeps
/// them alive without a dedicated keep-alive endpoint. Not a tuned rent
/// policy — see README.
pub const BUMP_AMOUNT: u32 = 535_679; // ~30 days at 5s/ledger
pub const BUMP_THRESHOLD: u32 = BUMP_AMOUNT - 17_280; // ~1 day of slack

/// Computes `amount * bps / BPS_DENOMINATOR` using checked arithmetic.
///
/// Returns `None` on overflow rather than panicking so callers can map it
/// to their own `Overflow` error variant.
pub fn bps_amount(amount: i128, bps: u32) -> Option<i128> {
    amount
        .checked_mul(bps as i128)?
        .checked_div(BPS_DENOMINATOR as i128)
}

/// One-time setup of a contract's singleton admin/verifier address in
/// instance storage. Shared by Escrow and Registry, whose `initialize`
/// functions differ only in their error enum and any contract-specific
/// seeding (e.g. Escrow also seeds a deal counter after calling this).
pub fn initialize_singleton<K, E>(
    env: &Env,
    key: &K,
    admin: &Address,
    already_initialized: E,
) -> Result<(), E>
where
    K: IntoVal<Env, Val>,
{
    if env.storage().instance().has(key) {
        return Err(already_initialized);
    }
    admin.require_auth();
    env.storage().instance().set(key, admin);
    env.storage()
        .instance()
        .extend_ttl(BUMP_THRESHOLD, BUMP_AMOUNT);
    Ok(())
}

/// Rotates a contract's singleton admin/verifier address in instance
/// storage. Shared by Escrow and Registry's `set_verifier`, which differ
/// only in their error enum.
///
/// Single-step: `current` must both match the stored address and sign the
/// call, then `new` replaces it immediately. No propose/accept two-step —
/// a typo'd `new` locks out the role with no recovery path, so callers
/// must double-check `new` off-chain before submitting. Two-step rotation
/// is real future hardening, deferred to keep this pass's storage layout
/// unchanged.
pub fn rotate_singleton<K, E>(
    env: &Env,
    key: &K,
    current: &Address,
    new: &Address,
    not_initialized: E,
    not_current: E,
) -> Result<(), E>
where
    K: IntoVal<Env, Val>,
{
    let stored: Address = env.storage().instance().get(key).ok_or(not_initialized)?;
    current.require_auth();
    if *current != stored {
        return Err(not_current);
    }
    env.storage().instance().set(key, new);
    env.storage()
        .instance()
        .extend_ttl(BUMP_THRESHOLD, BUMP_AMOUNT);
    Ok(())
}

/// Reads a contract's singleton admin/verifier address, refreshing
/// instance storage's TTL on every call.
///
/// Instance storage's TTL is otherwise only touched once, at
/// `initialize` (and now at `set_verifier`) — routine activity (funding a
/// deal, registering a creator) never re-extends it on its own.
/// Piggybacking the TTL refresh onto every authenticated read (this
/// function is the sole place both contracts look up their verifier)
/// keeps the entry alive for as long as the contract sees any
/// verifier-gated activity at all.
pub fn require_singleton<K, E>(env: &Env, key: &K, not_initialized: E) -> Result<Address, E>
where
    K: IntoVal<Env, Val>,
{
    let addr = env.storage().instance().get(key).ok_or(not_initialized)?;
    env.storage()
        .instance()
        .extend_ttl(BUMP_THRESHOLD, BUMP_AMOUNT);
    Ok(addr)
}

#[cfg(any(test, feature = "testutils"))]
pub mod test_utils;

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn bps_amount_computes_proportional_share() {
        assert_eq!(bps_amount(10_000, 7_500), Some(7_500));
        assert_eq!(bps_amount(10_000, 1_500), Some(1_500));
        assert_eq!(bps_amount(10_000, 1_000), Some(1_000));
    }

    #[test]
    fn bps_amount_handles_zero() {
        assert_eq!(bps_amount(0, 5_000), Some(0));
        assert_eq!(bps_amount(1_000, 0), Some(0));
    }

    #[test]
    fn bps_amount_overflows_to_none() {
        assert_eq!(bps_amount(i128::MAX, BPS_DENOMINATOR), None);
    }
}
