#![no_std]

//! Shared, domain-agnostic helpers used by more than one CreatorPesa contract.
//!
//! Deliberately thin: error and event types stay per-contract because
//! Escrow, Splitter, and Registry have genuinely distinct failure and
//! auditing surfaces (see each contract's `error.rs` / `event.rs`).

/// Denominator basis-point splits are expressed against (100.00%).
pub const BPS_DENOMINATOR: u32 = 10_000;

/// Computes `amount * bps / BPS_DENOMINATOR` using checked arithmetic.
///
/// Returns `None` on overflow rather than panicking so callers can map it
/// to their own `Overflow` error variant.
pub fn bps_amount(amount: i128, bps: u32) -> Option<i128> {
    amount
        .checked_mul(bps as i128)?
        .checked_div(BPS_DENOMINATOR as i128)
}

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
