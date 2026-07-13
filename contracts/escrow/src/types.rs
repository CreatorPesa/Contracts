use soroban_sdk::{contracttype, Address, BytesN};

/// A deal's lifecycle state: `Funded → DeliveryAttested → Released` (or
/// `→ Disputed → Resolved/Refunded`). Modeled here with 5 stored states
/// rather than 6: the "dispute window" is a *time range* within
/// `DeliveryAttested` (from `delivery_attested_at` to
/// `+ dispute_window_secs`), not a separately stored state — deliberate
/// simplification, not an oversight.
#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DealStatus {
    Funded,
    DeliveryAttested,
    Disputed,
    Released,
    Resolved,
    Refunded,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Deal {
    pub sponsor: Address,
    pub creator: Address,
    /// Resolves disputes. Distinct from the contract-wide `Verifier` —
    /// the verifier attests delivery (an oracle role), the arbiter
    /// resolves disputes (a judging role). Keeping them separate means a
    /// compromised or careless verifier can't also decide dispute payouts.
    pub arbiter: Address,
    pub token: Address,
    pub amount: i128,
    pub deliverable_hash: BytesN<32>,
    pub dispute_window_secs: u64,
    pub status: DealStatus,
    pub delivery_attested_at: Option<u64>,
    /// Optional Payment Splitter contract to route the creator's payout
    /// through, for deals where the creator has collaborators configured.
    pub splitter: Option<Address>,
    pub created_at: u64,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// Instance storage: the backend's delivery-attestation key.
    Verifier,
    /// Instance storage: monotonically increasing deal ID counter.
    NextDealId,
    /// Persistent storage: one entry per deal.
    Deal(u64),
}
