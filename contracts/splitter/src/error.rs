use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum SplitterError {
    /// Shares are empty, don't sum to 10,000 bps, contain a duplicate
    /// recipient, a zero-bps share, or exceed `MAX_SPLIT_SHARES`.
    InvalidSplitConfig = 1,
    NoSplitConfigured = 2,
    InvalidAmount = 3,
    Overflow = 4,
}
