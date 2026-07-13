use soroban_sdk::{contracttype, Address, String, Symbol};

/// A verified creator's on-chain record.
///
/// `platform` is a short tag (e.g. `Symbol::new(&env, "youtube")`) rather
/// than a full string, since it's drawn from a small, known set of
/// platforms and Symbols are cheaper to store/compare on-chain.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreatorRecord {
    pub wallet: Address,
    pub verified_at: u64,
    pub platform: Symbol,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// Instance storage: the sole address authorized to write registry
    /// entries (the CreatorPesa backend's verifier key).
    Verifier,
    /// Persistent storage: one entry per platform channel ID.
    ///
    /// `String` (not `Symbol`) because channel IDs (e.g. YouTube's) use a
    /// base64url-ish charset that `Symbol` (alphanumeric + `_` only) can't
    /// represent.
    Channel(String),
}
