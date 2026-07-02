use migration_privacy_feedback::{
    DenominationPolicy, MempoolConfig, ObservedState, ParseConfig, PlanTxKind, PlannedMigrationTx,
    StagedScenarioConfig, build_staged_scenario, evaluate_plan, parse_raw_transaction,
    plan::MigrationPlan,
    privacy::time_bucket,
    types::{ObservationSource, ObservedMigrationTx},
};
use proptest::{
    strategy::{Strategy, ValueTree},
    test_runner::TestRunner,
};
use zcash_client_backend::proto::service::RawTransaction;
use zcash_primitives::transaction::{
    Authorized, TransactionData, TxVersion, components::orchard::testing as orchard_testing,
};
use zcash_protocol::consensus::BranchId;

fn fixture_v5_orchard_tx_bytes(required_positive: bool) -> (Vec<u8>, i64) {
    let mut runner = TestRunner::default();
    let strategy = orchard_testing::arb_bundle_for_version(TxVersion::V5);
    for _ in 0..256 {
        let maybe_bundle = strategy.new_tree(&mut runner).unwrap().current();
        let Some(bundle) = maybe_bundle else {
            continue;
        };
        let value_balance = i64::from(bundle.value_balance());
        if required_positive && value_balance <= 0 {
            continue;
        }

        let tx = TransactionData::<Authorized>::from_parts(
            TxVersion::V5,
            BranchId::Nu6_2,
            0,
            1u32.into(),
            None,
            None,
            None,
            Some(bundle),
        )
        .freeze()
        .unwrap();
        let mut bytes = Vec::new();
        tx.write(&mut bytes).unwrap();
        return (bytes, value_balance);
    }

    panic!("failed to generate Orchard fixture");
}

#[test]
fn test_parse_value_balance() {
    let (bytes, expected_value_balance) = fixture_v5_orchard_tx_bytes(true);
    let parsed = parse_raw_transaction(&bytes, ParseConfig::default())
        .unwrap()
        .unwrap();

    assert_eq!(parsed.orchard_value_balance_zat, expected_value_balance);
    assert_eq!(parsed.migration_amount_zat, expected_value_balance);
}

#[test]
fn test_sign_convention() {
    let (bytes, expected_value_balance) = fixture_v5_orchard_tx_bytes(true);
    let parsed = parse_raw_transaction(&bytes, ParseConfig::default())
        .unwrap()
        .unwrap();

    assert!(expected_value_balance > 0);
    assert_eq!(parsed.migration_amount_zat, expected_value_balance);
}

#[test]
fn test_pending_by_source() {
    let (bytes, _) = fixture_v5_orchard_tx_bytes(true);
    let parse_config = ParseConfig::default();
    let config = MempoolConfig {
        bucket_seconds: 300,
        pending_ttl: std::time::Duration::from_secs(60),
    };
    let mut state = ObservedState::new();

    let observed_a = state
        .ingest_mempool_raw(
            RawTransaction {
                data: bytes.clone(),
                height: 0,
            },
            parse_config,
            &config,
            1_700_000_000,
        )
        .unwrap();
    assert!(matches!(
        observed_a.source,
        ObservationSource::PendingMempool
    ));

    let observed_b = state
        .ingest_mempool_raw(
            RawTransaction {
                data: bytes,
                height: 2_500_000,
            },
            parse_config,
            &config,
            1_700_000_100,
        )
        .unwrap();
    assert!(matches!(
        observed_b.source,
        ObservationSource::PendingMempool
    ));
}

#[test]
fn test_denomination_match() {
    let bucket_seconds = 300;
    let plan_time = 1_700_000_000;
    let bucket = time_bucket(plan_time, bucket_seconds);
    let plan = MigrationPlan {
        plan_unix_time: plan_time,
        transactions: vec![
            PlannedMigrationTx {
                net_amount_zat: 50,
                kind: PlanTxKind::StandardDenomination,
            },
            PlannedMigrationTx {
                net_amount_zat: 20,
                kind: PlanTxKind::StandardDenomination,
            },
            PlannedMigrationTx {
                net_amount_zat: 7,
                kind: PlanTxKind::Residual,
            },
        ],
    };
    let observed = vec![
        ObservedMigrationTx::new(
            "a".to_owned(),
            50,
            plan_time,
            bucket,
            ObservationSource::PendingMempool,
        ),
        ObservedMigrationTx::new(
            "b".to_owned(),
            50,
            plan_time + 1,
            bucket,
            ObservationSource::Confirmed { height: 10 },
        ),
        ObservedMigrationTx::new(
            "c".to_owned(),
            20,
            plan_time + 2,
            bucket,
            ObservationSource::Confirmed { height: 11 },
        ),
        ObservedMigrationTx::new(
            "d".to_owned(),
            20,
            plan_time + 3,
            bucket,
            ObservationSource::Confirmed { height: 12 },
        ),
        ObservedMigrationTx::new(
            "e".to_owned(),
            20,
            plan_time + 4,
            bucket,
            ObservationSource::PendingMempool,
        ),
        ObservedMigrationTx::new(
            "f".to_owned(),
            7,
            plan_time + 5,
            bucket + 1,
            ObservationSource::PendingMempool,
        ),
    ];

    let feedback = evaluate_plan(&plan, &observed, bucket_seconds);
    assert_eq!(feedback.per_tx[0].anonymity_set, 3);
    assert!(!feedback.per_tx[0].is_singleton);
    assert_eq!(feedback.per_tx[1].anonymity_set, 4);
    assert!(!feedback.per_tx[1].is_singleton);
    assert_eq!(feedback.per_tx[2].anonymity_set, 1);
    assert!(feedback.per_tx[2].is_singleton);
}

#[test]
fn test_residual_flag() {
    let bucket_seconds = 300;
    let plan_time = 1_700_000_000;
    let bucket = time_bucket(plan_time, bucket_seconds);

    let unique_residual_plan = MigrationPlan {
        plan_unix_time: plan_time,
        transactions: vec![PlannedMigrationTx {
            net_amount_zat: 13,
            kind: PlanTxKind::Residual,
        }],
    };
    let unique_observed = vec![ObservedMigrationTx::new(
        "x".to_owned(),
        50,
        plan_time,
        bucket,
        ObservationSource::PendingMempool,
    )];
    let unique_feedback = evaluate_plan(&unique_residual_plan, &unique_observed, bucket_seconds);
    assert!(unique_feedback.per_tx[0].is_residual);
    assert!(unique_feedback.per_tx[0].is_singleton);

    let colliding_observed = vec![
        ObservedMigrationTx::new(
            "a".to_owned(),
            13,
            plan_time,
            bucket,
            ObservationSource::PendingMempool,
        ),
        ObservedMigrationTx::new(
            "b".to_owned(),
            13,
            plan_time + 1,
            bucket,
            ObservationSource::Confirmed { height: 22 },
        ),
    ];
    let colliding_feedback =
        evaluate_plan(&unique_residual_plan, &colliding_observed, bucket_seconds);
    assert!(!colliding_feedback.per_tx[0].is_singleton);
    assert_eq!(colliding_feedback.per_tx[0].anonymity_set, 3);
}

#[test]
fn test_skip_malformed() {
    let parse_config = ParseConfig::default();
    let config = MempoolConfig::default();
    let mut state = ObservedState::new();

    let observed = state.ingest_mempool_raw(
        RawTransaction {
            data: vec![0xde, 0xad, 0xbe, 0xef],
            height: 0,
        },
        parse_config,
        &config,
        1_700_000_000,
    );

    assert!(observed.is_none());
    assert!(state.observed().is_empty());
}

#[test]
fn test_vizor_plan_matches_example() {
    let policy = DenominationPolicy::vizor_default();
    let plan = policy.plan_for_total(1_234_510_000, 1_700_000_000).unwrap();
    let amounts = plan
        .transactions
        .iter()
        .map(|entry| entry.net_amount_zat)
        .collect::<Vec<_>>();

    assert_eq!(
        amounts,
        vec![1_000_000_000, 100_000_000, 100_000_000, 34_500_000]
    );
    assert!(matches!(
        plan.transactions.last().map(|entry| &entry.kind),
        Some(PlanTxKind::Residual)
    ));
}

#[test]
fn test_staged_scenario_produces_blended_denominations_and_residual_singleton() {
    let scenario = build_staged_scenario(StagedScenarioConfig::default()).unwrap();
    let feedback = scenario.feedback();

    assert!(scenario.pending_tx_count > 0);
    assert!(scenario.confirmed_tx_count > 0);
    assert!(
        feedback
            .per_tx
            .iter()
            .any(|entry| { !entry.is_residual && !entry.is_singleton && entry.anonymity_set > 1 })
    );
    assert!(
        feedback
            .per_tx
            .iter()
            .any(|entry| entry.is_residual && entry.is_singleton)
    );
}
