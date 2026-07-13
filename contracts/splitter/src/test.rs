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
    let depositor = Address::generate(&env);
    let (token, _token_client, _sac_client) = create_token_contract(&env, &admin);

    let result = client.try_distribute(&depositor, &token, &creator, &1_000);
    assert_eq!(result, Err(Ok(SplitterError::NoSplitConfigured)));
}

#[test]
fn distribute_splits_atomically_with_dust_on_last_share() {
    let (env, client, creator) = setup();
    let collaborator = Address::generate(&env);
    let admin = Address::generate(&env);
    let depositor = Address::generate(&env);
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
    sac_client.mint(&depositor, &amount);
    token_client.approve(
        &depositor,
        &client.address,
        &amount,
        &(env.ledger().sequence() + 1),
    );

    client.distribute(&depositor, &token, &creator, &amount);

    let creator_balance = token_client.balance(&creator);
    let collaborator_balance = token_client.balance(&collaborator);
    assert_eq!(creator_balance, 333);
    assert_eq!(collaborator_balance, 667);
    assert_eq!(creator_balance + collaborator_balance, amount);
    assert_eq!(token_client.balance(&depositor), 0);
    assert_eq!(token_client.balance(&client.address), 0);
}

#[test]
fn distribute_cannot_exceed_depositors_allowance() {
    let (env, client, creator) = setup();
    let admin = Address::generate(&env);
    let depositor = Address::generate(&env);
    let (token, token_client, sac_client) = create_token_contract(&env, &admin);

    client.configure_splits(
        &creator,
        &vec![
            &env,
            SplitShare {
                recipient: creator.clone(),
                bps: 10_000,
            },
        ],
    );

    // depositor holds funds but never approved the splitter to spend
    // them — distribute must not be able to touch this balance at all,
    // regardless of who calls it or what amount they claim.
    let amount: i128 = 1_000;
    sac_client.mint(&depositor, &amount);

    let result = client.try_distribute(&depositor, &token, &creator, &amount);
    assert!(result.is_err());
    assert_eq!(token_client.balance(&depositor), amount);
}

#[test]
fn distribute_does_not_touch_a_different_depositors_stray_balance() {
    let (env, client, creator) = setup();
    let other_creator = Address::generate(&env);
    let admin = Address::generate(&env);
    let honest_depositor = Address::generate(&env);
    let (token, token_client, sac_client) = create_token_contract(&env, &admin);

    client.configure_splits(
        &creator,
        &vec![
            &env,
            SplitShare {
                recipient: creator.clone(),
                bps: 10_000,
            },
        ],
    );
    client.configure_splits(
        &other_creator,
        &vec![
            &env,
            SplitShare {
                recipient: other_creator.clone(),
                bps: 10_000,
            },
        ],
    );

    // Tokens sitting directly in the splitter's own balance (e.g. sent by
    // mistake, or left over from some unrelated interaction) must not be
    // usable as ad-hoc funding for an unrelated creator's distribute call
    // — the pull only ever draws on an explicit depositor allowance.
    let stray_amount: i128 = 500;
    sac_client.mint(&client.address, &stray_amount);

    let claimed_amount: i128 = 500;
    let result = client.try_distribute(&honest_depositor, &token, &other_creator, &claimed_amount);
    assert!(result.is_err());
    assert_eq!(token_client.balance(&client.address), stray_amount);
    assert_eq!(token_client.balance(&other_creator), 0);
}

#[test]
fn remove_splits_clears_config_and_reverts_distribute_to_no_split_configured() {
    let (env, client, creator) = setup();
    client.configure_splits(
        &creator,
        &vec![
            &env,
            SplitShare {
                recipient: creator.clone(),
                bps: 10_000,
            },
        ],
    );

    client.remove_splits(&creator);

    let result = client.try_get_split_config(&creator);
    assert_eq!(result, Err(Ok(SplitterError::NoSplitConfigured)));

    let admin = Address::generate(&env);
    let depositor = Address::generate(&env);
    let (token, _token_client, _sac_client) = create_token_contract(&env, &admin);
    let distribute_result = client.try_distribute(&depositor, &token, &creator, &1_000);
    assert_eq!(distribute_result, Err(Ok(SplitterError::NoSplitConfigured)));
}

#[test]
fn remove_splits_with_no_config_fails() {
    let (_env, client, creator) = setup();

    let result = client.try_remove_splits(&creator);
    assert_eq!(result, Err(Ok(SplitterError::NoSplitConfigured)));
}
