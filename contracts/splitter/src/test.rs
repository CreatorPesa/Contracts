use crate::{error::SplitterError, types::SplitShare, PaymentSplitter, PaymentSplitterClient};
use creatorpesa_common::test_utils::create_token_contract;
use soroban_sdk::{testutils::Address as _, vec, Address, Env};

fn setup<'a>() -> (Env, PaymentSplitterClient<'a>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(PaymentSplitter, ());
    let client = PaymentSplitterClient::new(&env, &contract_id);
    let creator = Address::generate(&env);
    (env, client, creator)
}

#[test]
fn configure_splits_happy_path() {
    let (env, client, creator) = setup();
    let collaborator = Address::generate(&env);
    let shares = vec![
        &env,
        SplitShare {
            recipient: creator.clone(),
            bps: 7_500,
        },
        SplitShare {
            recipient: collaborator.clone(),
            bps: 2_500,
        },
    ];

    client.configure_splits(&creator, &shares);

    let config = client.get_split_config(&creator);
    assert_eq!(config.shares.len(), 2);
}

#[test]
fn configure_splits_with_bad_sum_fails() {
    let (env, client, creator) = setup();
    let shares = vec![
        &env,
        SplitShare {
            recipient: creator.clone(),
            bps: 5_000,
        },
    ];

    let result = client.try_configure_splits(&creator, &shares);
    assert_eq!(result, Err(Ok(SplitterError::InvalidSplitConfig)));
}

#[test]
fn configure_splits_with_duplicate_recipient_fails() {
    let (env, client, creator) = setup();
    let shares = vec![
        &env,
        SplitShare {
            recipient: creator.clone(),
            bps: 5_000,
        },
        SplitShare {
            recipient: creator.clone(),
            bps: 5_000,
        },
    ];

    let result = client.try_configure_splits(&creator, &shares);
    assert_eq!(result, Err(Ok(SplitterError::InvalidSplitConfig)));
}

#[test]
fn distribute_with_no_config_fails() {
    let (env, client, creator) = setup();
    let admin = Address::generate(&env);
    let (token, _token_client, _sac_client) = create_token_contract(&env, &admin);

    let result = client.try_distribute(&token, &creator, &1_000);
    assert_eq!(result, Err(Ok(SplitterError::NoSplitConfigured)));
}

#[test]
fn distribute_splits_atomically_with_dust_on_last_share() {
    let (env, client, creator) = setup();
    let collaborator = Address::generate(&env);
    let admin = Address::generate(&env);
    let (token, token_client, sac_client) = create_token_contract(&env, &admin);

    // 1/3 + 2/3 bps split against an amount that doesn't divide evenly,
    // to exercise the dust-to-last-share behavior.
    let shares = vec![
        &env,
        SplitShare {
            recipient: creator.clone(),
            bps: 3_333,
        },
        SplitShare {
            recipient: collaborator.clone(),
            bps: 6_667,
        },
    ];
    client.configure_splits(&creator, &shares);

    let amount: i128 = 1_000;
    sac_client.mint(&client.address, &amount);

    client.distribute(&token, &creator, &amount);

    let creator_balance = token_client.balance(&creator);
    let collaborator_balance = token_client.balance(&collaborator);
    assert_eq!(creator_balance, 333);
    assert_eq!(collaborator_balance, 667);
    assert_eq!(creator_balance + collaborator_balance, amount);
    assert_eq!(token_client.balance(&client.address), 0);
}
