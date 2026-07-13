use crate::{error::RegistryError, CreatorRegistry, CreatorRegistryClient};
use soroban_sdk::{testutils::Address as _, Address, Env, String, Symbol};

fn setup<'a>() -> (Env, CreatorRegistryClient<'a>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(CreatorRegistry, ());
    let client = CreatorRegistryClient::new(&env, &contract_id);
    let verifier = Address::generate(&env);
    client.initialize(&verifier);
    (env, client, verifier)
}

#[test]
fn register_creator_by_verifier_succeeds() {
    let (env, client, verifier) = setup();
    let wallet = Address::generate(&env);
    let channel_id = String::from_str(&env, "UC_test_channel_123");
    let platform = Symbol::new(&env, "youtube");

    client.register_creator(&verifier, &channel_id, &wallet, &platform);

    let record = client.get_creator(&channel_id);
    assert_eq!(record.wallet, wallet);
    assert_eq!(record.platform, platform);
    assert!(client.is_verified(&channel_id, &wallet));
}

#[test]
fn register_creator_by_non_verifier_fails() {
    let (env, client, _verifier) = setup();
    let impostor = Address::generate(&env);
    let wallet = Address::generate(&env);
    let channel_id = String::from_str(&env, "UC_test_channel_123");
    let platform = Symbol::new(&env, "youtube");

    let result = client.try_register_creator(&impostor, &channel_id, &wallet, &platform);
    assert_eq!(result, Err(Ok(RegistryError::NotVerifier)));
}

#[test]
fn get_creator_on_unregistered_channel_fails() {
    let (env, client, _verifier) = setup();
    let channel_id = String::from_str(&env, "UC_never_registered");

    let result = client.try_get_creator(&channel_id);
    assert_eq!(result, Err(Ok(RegistryError::ChannelNotFound)));
}

#[test]
fn is_verified_returns_false_for_wrong_wallet_or_unknown_channel() {
    let (env, client, verifier) = setup();
    let wallet = Address::generate(&env);
    let other_wallet = Address::generate(&env);
    let channel_id = String::from_str(&env, "UC_test_channel_123");
    let unknown_channel = String::from_str(&env, "UC_unknown");
    let platform = Symbol::new(&env, "youtube");

    client.register_creator(&verifier, &channel_id, &wallet, &platform);

    assert!(!client.is_verified(&channel_id, &other_wallet));
    assert!(!client.is_verified(&unknown_channel, &wallet));
}

#[test]
fn re_registration_upserts_wallet() {
    let (env, client, verifier) = setup();
    let old_wallet = Address::generate(&env);
    let new_wallet = Address::generate(&env);
    let channel_id = String::from_str(&env, "UC_test_channel_123");
    let platform = Symbol::new(&env, "youtube");

    client.register_creator(&verifier, &channel_id, &old_wallet, &platform);
    client.register_creator(&verifier, &channel_id, &new_wallet, &platform);

    let record = client.get_creator(&channel_id);
    assert_eq!(record.wallet, new_wallet);
    assert!(client.is_verified(&channel_id, &new_wallet));
    assert!(!client.is_verified(&channel_id, &old_wallet));
}

#[test]
fn set_verifier_by_current_verifier_rotates_and_old_key_loses_access() {
    let (env, client, verifier) = setup();
    let new_verifier = Address::generate(&env);
    let wallet = Address::generate(&env);
    let channel_id = String::from_str(&env, "UC_test_channel_123");
    let platform = Symbol::new(&env, "youtube");

    client.set_verifier(&verifier, &new_verifier);

    let result = client.try_register_creator(&verifier, &channel_id, &wallet, &platform);
    assert_eq!(result, Err(Ok(RegistryError::NotVerifier)));

    client.register_creator(&new_verifier, &channel_id, &wallet, &platform);
    assert!(client.is_verified(&channel_id, &wallet));
}

#[test]
fn set_verifier_by_non_verifier_fails() {
    let (env, client, _verifier) = setup();
    let impostor = Address::generate(&env);
    let new_verifier = Address::generate(&env);

    let result = client.try_set_verifier(&impostor, &new_verifier);
    assert_eq!(result, Err(Ok(RegistryError::NotVerifier)));
}
