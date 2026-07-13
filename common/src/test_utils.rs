//! Shared test-only helpers for spinning up a Stellar Asset Contract (SAC)
//! as the payment token in contract unit tests. Kept here so Escrow's and
//! Splitter's `test.rs` don't duplicate token-setup boilerplate.

use soroban_sdk::{token, Address, Env};

/// Registers a Stellar Asset Contract admin'd by `admin` and returns its
/// address alongside `token::Client`/`token::StellarAssetClient` handles
/// for transferring and minting in tests.
pub fn create_token_contract<'a>(
    env: &Env,
    admin: &Address,
) -> (Address, token::Client<'a>, token::StellarAssetClient<'a>) {
    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let address = sac.address();
    (
        address.clone(),
        token::Client::new(env, &address),
        token::StellarAssetClient::new(env, &address),
    )
}
