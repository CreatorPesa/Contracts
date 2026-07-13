use soroban_sdk::contracterror;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum EscrowError {
    NotInitialized = 1,
    AlreadyInitialized = 2,
    NotVerifier = 3,
    NotArbiter = 4,
    NotSponsorOrCreator = 5,
    InvalidAmount = 6,
    /// The arbiter address equals the sponsor, creator, or verifier —
    /// disputes must be resolved by a genuinely independent party.
    InvalidArbiter = 7,
    DealNotFound = 8,
    /// The deal isn't in the status a given function requires
    /// (e.g. calling `release` on a deal still `Disputed`).
    InvalidDealStatus = 9,
    DisputeWindowActive = 10,
    DisputeWindowClosed = 11,
    /// `resolve_dispute`'s `creator_bps` argument is outside `0..=10000`.
    InvalidSplitBps = 12,
    Overflow = 13,
    /// `fund`'s `dispute_window_secs` is outside
    /// `MIN_DISPUTE_WINDOW_SECS..=MAX_DISPUTE_WINDOW_SECS`.
    InvalidDisputeWindow = 14,
}
