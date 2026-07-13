use crate::{error::EscrowError, types::DealStatus, Escrow, EscrowClient};
use creatorpesa_common::test_utils::create_token_contract;
use creatorpesa_splitter::{types::SplitShare, PaymentSplitter, PaymentSplitterClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    vec, Address, BytesN, Env,
};

const DISPUTE_WINDOW_SECS: u64 = 72 * 60 * 60; // 72h
const DEAL_AMOUNT: i128 = 10_000;

struct Setup<'a> {
    env: Env,
    client: EscrowClient<'a>,
    verifier: Address,
    sponsor: Address,
    creator: Address,
    arbiter: Address,
    token: Address,
    token_client: soroban_sdk::token::Client<'a>,
}

fn setup() -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(Escrow, ());
    let client = EscrowClient::new(&env, &contract_id);

    let verifier = Address::generate(&env);
    let sponsor = Address::generate(&env);
    let creator = Address::generate(&env);
    let arbiter = Address::generate(&env);

    client.initialize(&verifier);

    let (token, token_client, sac_client) = create_token_contract(&env, &Address::generate(&env));
    sac_client.mint(&sponsor, &(DEAL_AMOUNT * 10));

    Setup {
        env,
        client,
        verifier,
        sponsor,
        creator,
        arbiter,
        token,
        token_client,
    }
}

fn hash(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7u8; 32])
}

fn fund_deal(s: &Setup) -> u64 {
    s.client.fund(
        &s.sponsor,
        &s.creator,
        &s.arbiter,
        &s.token,
        &DEAL_AMOUNT,
        &hash(&s.env),
        &DISPUTE_WINDOW_SECS,
        &None,
    )
}

#[test]
fn fund_locks_funds_and_stores_funded_status() {
    let s = setup();
    let deal_id = fund_deal(&s);

    assert_eq!(s.token_client.balance(&s.client.address), DEAL_AMOUNT);
    let deal = s.client.get_deal(&deal_id);
    assert_eq!(deal.status, DealStatus::Funded);
    assert_eq!(deal.amount, DEAL_AMOUNT);
}

#[test]
fn attest_delivery_by_verifier_opens_window() {
    let s = setup();
    let deal_id = fund_deal(&s);

    s.client.attest_delivery(&deal_id, &s.verifier);

    let deal = s.client.get_deal(&deal_id);
    assert_eq!(deal.status, DealStatus::DeliveryAttested);
    assert!(deal.delivery_attested_at.is_some());
}

#[test]
fn attest_delivery_by_non_verifier_fails() {
    let s = setup();
    let deal_id = fund_deal(&s);
    let impostor = Address::generate(&s.env);

    let result = s.client.try_attest_delivery(&deal_id, &impostor);
    assert_eq!(result, Err(Ok(EscrowError::NotVerifier)));
}

#[test]
fn release_before_window_closes_fails() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);

    let result = s.client.try_release(&deal_id);
    assert_eq!(result, Err(Ok(EscrowError::DisputeWindowActive)));
}

#[test]
fn release_after_window_pays_creator_directly() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);

    s.env
        .ledger()
        .set_timestamp(s.env.ledger().timestamp() + DISPUTE_WINDOW_SECS + 1);
    s.client.release(&deal_id);

    assert_eq!(s.token_client.balance(&s.creator), DEAL_AMOUNT);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
    assert_eq!(s.client.get_deal(&deal_id).status, DealStatus::Released);
}

#[test]
fn release_after_window_with_splitter_pays_via_distribute() {
    let s = setup();
    let collaborator = Address::generate(&s.env);

    let splitter_id = s.env.register(PaymentSplitter, ());
    let splitter_client = PaymentSplitterClient::new(&s.env, &splitter_id);
    splitter_client.configure_splits(
        &s.creator,
        &vec![
            &s.env,
            SplitShare {
                recipient: s.creator.clone(),
                bps: 8_000,
            },
            SplitShare {
                recipient: collaborator.clone(),
                bps: 2_000,
            },
        ],
    );

    let deal_id = s.client.fund(
        &s.sponsor,
        &s.creator,
        &s.arbiter,
        &s.token,
        &DEAL_AMOUNT,
        &hash(&s.env),
        &DISPUTE_WINDOW_SECS,
        &Some(splitter_id),
    );
    s.client.attest_delivery(&deal_id, &s.verifier);
    s.env
        .ledger()
        .set_timestamp(s.env.ledger().timestamp() + DISPUTE_WINDOW_SECS + 1);
    s.client.release(&deal_id);

    assert_eq!(s.token_client.balance(&s.creator), 8_000);
    assert_eq!(s.token_client.balance(&collaborator), 2_000);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
}

#[test]
fn raise_dispute_by_sponsor_succeeds() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);

    s.client.raise_dispute(&deal_id, &s.sponsor);

    assert_eq!(s.client.get_deal(&deal_id).status, DealStatus::Disputed);
}

#[test]
fn raise_dispute_by_outsider_fails() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);
    let outsider = Address::generate(&s.env);

    let result = s.client.try_raise_dispute(&deal_id, &outsider);
    assert_eq!(result, Err(Ok(EscrowError::NotSponsorOrCreator)));
}

#[test]
fn raise_dispute_after_window_closed_fails() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);
    s.env
        .ledger()
        .set_timestamp(s.env.ledger().timestamp() + DISPUTE_WINDOW_SECS + 1);

    let result = s.client.try_raise_dispute(&deal_id, &s.creator);
    assert_eq!(result, Err(Ok(EscrowError::DisputeWindowClosed)));
}

#[test]
fn resolve_dispute_by_arbiter_splits_correctly() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);
    s.client.raise_dispute(&deal_id, &s.sponsor);

    s.client.resolve_dispute(&deal_id, &s.arbiter, &6_000);

    assert_eq!(s.token_client.balance(&s.creator), 6_000);
    assert_eq!(
        s.token_client.balance(&s.sponsor),
        DEAL_AMOUNT * 10 - DEAL_AMOUNT + 4_000
    );
    assert_eq!(s.client.get_deal(&deal_id).status, DealStatus::Resolved);
}

#[test]
fn resolve_dispute_by_non_arbiter_fails() {
    let s = setup();
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);
    s.client.raise_dispute(&deal_id, &s.sponsor);
    let impostor = Address::generate(&s.env);

    let result = s.client.try_resolve_dispute(&deal_id, &impostor, &5_000);
    assert_eq!(result, Err(Ok(EscrowError::NotArbiter)));
}

#[test]
fn refund_by_arbiter_returns_full_amount_to_sponsor() {
    let s = setup();
    let sponsor_starting_balance = s.token_client.balance(&s.sponsor);
    let deal_id = fund_deal(&s);
    s.client.attest_delivery(&deal_id, &s.verifier);
    s.client.raise_dispute(&deal_id, &s.creator);

    s.client.refund(&deal_id, &s.arbiter);

    assert_eq!(s.token_client.balance(&s.sponsor), sponsor_starting_balance);
    assert_eq!(s.client.get_deal(&deal_id).status, DealStatus::Refunded);
}

#[test]
fn fund_with_invalid_arbiter_fails() {
    let s = setup();
    let result = s.client.try_fund(
        &s.sponsor,
        &s.creator,
        &s.sponsor, // arbiter == sponsor, invalid
        &s.token,
        &DEAL_AMOUNT,
        &hash(&s.env),
        &DISPUTE_WINDOW_SECS,
        &None,
    );
    assert_eq!(result, Err(Ok(EscrowError::InvalidArbiter)));
}

#[test]
fn set_verifier_by_current_verifier_rotates_and_old_key_loses_access() {
    let s = setup();
    let new_verifier = Address::generate(&s.env);
    let deal_id = fund_deal(&s);

    s.client.set_verifier(&s.verifier, &new_verifier);

    let result = s.client.try_attest_delivery(&deal_id, &s.verifier);
    assert_eq!(result, Err(Ok(EscrowError::NotVerifier)));

    s.client.attest_delivery(&deal_id, &new_verifier);
    assert_eq!(
        s.client.get_deal(&deal_id).status,
        DealStatus::DeliveryAttested
    );
}

#[test]
fn set_verifier_by_non_verifier_fails() {
    let s = setup();
    let impostor = Address::generate(&s.env);
    let new_verifier = Address::generate(&s.env);

    let result = s.client.try_set_verifier(&impostor, &new_verifier);
    assert_eq!(result, Err(Ok(EscrowError::NotVerifier)));
}
