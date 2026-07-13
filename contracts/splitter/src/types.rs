use soroban_sdk::{contracttype, Address, Vec};

/// One recipient's share of a creator's incoming payments, in basis points
/// out of `creatorpesa_common::BPS_DENOMINATOR`.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitShare {
    pub recipient: Address,
    pub bps: u32,
}

/// A creator's full split configuration. `shares` must sum to exactly
/// `BPS_DENOMINATOR` (validated in `configure_splits`).
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitConfig {
    pub shares: Vec<SplitShare>,
    pub updated_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// Persistent storage: one split configuration per creator.
    SplitConfig(Address),
}
