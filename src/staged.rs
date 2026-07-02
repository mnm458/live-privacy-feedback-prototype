use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt, io,
    time::Duration,
};

use orchard::bundle::{Authorized as OrchardAuthorized, Bundle as OrchardBundle};
use proptest::{
    strategy::{Strategy, ValueTree},
    test_runner::TestRunner,
};
use zcash_client_backend::proto::service::RawTransaction;
use zcash_primitives::transaction::{
    Authorized, TransactionData, TxVersion, components::orchard::testing as orchard_testing,
};
use zcash_protocol::{consensus::BranchId, value::ZatBalance};

use crate::{
    MempoolConfig, ObservedState, ParseConfig, PlanError,
    parse::parse_raw_transaction,
    plan::{DenominationPolicy, MigrationPlan, PlanTxKind, VIZOR_PREP_FEE_ZAT, ZATOSHIS_PER_ZEC},
    privacy::evaluate_plan,
    types::{ObservationSource, ObservedMigrationTx},
};

#[derive(Clone, Debug)]
pub struct StagedScenarioConfig {
    pub user_count: usize,
    pub bucket_seconds: i64,
    pub base_unix_time: i64,
    pub pending_ttl: Duration,
    pub focus_user_input_zat: i64,
}

impl Default for StagedScenarioConfig {
    fn default() -> Self {
        Self {
            user_count: 60,
            bucket_seconds: 300,
            base_unix_time: 1_720_000_200,
            pending_ttl: Duration::from_secs(30 * 60),
            focus_user_input_zat: 2_345_688_901,
        }
    }
}

#[derive(Clone, Debug)]
pub struct StagedScenario {
    pub config: StagedScenarioConfig,
    pub policy: DenominationPolicy,
    pub plan: MigrationPlan,
    pub state: ObservedState,
    pub pending_tx_count: usize,
    pub confirmed_tx_count: usize,
    pub focus_residual_zat: Option<i64>,
}

impl StagedScenario {
    #[must_use]
    pub fn observed(&self) -> Vec<ObservedMigrationTx> {
        self.state.observed()
    }

    #[must_use]
    pub fn feedback(&self) -> crate::PlanPrivacyFeedback {
        evaluate_plan(&self.plan, &self.observed(), self.config.bucket_seconds)
    }
}

#[derive(Debug)]
pub enum StagedScenarioError {
    Plan(PlanError),
    BalanceRange(i64),
    TxGenerationExhausted(i64),
    TransactionWrite(io::Error),
    Parse(crate::ParseError),
    SyntheticTxMissingMigration(i64),
}

impl fmt::Display for StagedScenarioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(err) => write!(f, "{err}"),
            Self::BalanceRange(value) => write!(
                f,
                "failed to build a cleartext Orchard value balance for {value} zatoshis"
            ),
            Self::TxGenerationExhausted(value) => write!(
                f,
                "failed to synthesize a raw Orchard transaction for {value} zatoshis"
            ),
            Self::TransactionWrite(err) => {
                write!(f, "failed to serialize synthetic transaction: {err}")
            }
            Self::Parse(err) => write!(f, "failed to parse synthetic transaction: {err}"),
            Self::SyntheticTxMissingMigration(value) => write!(
                f,
                "synthetic transaction for {value} zatoshis did not parse back as an Orchard migration"
            ),
        }
    }
}

impl Error for StagedScenarioError {}

impl From<PlanError> for StagedScenarioError {
    fn from(value: PlanError) -> Self {
        Self::Plan(value)
    }
}

impl From<crate::ParseError> for StagedScenarioError {
    fn from(value: crate::ParseError) -> Self {
        Self::Parse(value)
    }
}

pub fn build_staged_scenario(
    config: StagedScenarioConfig,
) -> Result<StagedScenario, StagedScenarioError> {
    let policy = DenominationPolicy::vizor_default();
    let plan = policy.plan_for_total(config.focus_user_input_zat, config.base_unix_time)?;
    let focus_residual_zat = plan
        .transactions
        .iter()
        .find(|entry| matches!(entry.kind, PlanTxKind::Residual))
        .map(|entry| entry.net_amount_zat);

    let mempool_config = MempoolConfig {
        bucket_seconds: config.bucket_seconds,
        pending_ttl: config.pending_ttl,
    };
    let parse_config = ParseConfig::default();
    let mut state = ObservedState::new();
    let mut recent_confirmed = Vec::new();
    let mut residuals = HashSet::new();
    if let Some(residual) = focus_residual_zat {
        residuals.insert(residual);
    }

    let mut pending_tx_count = 0usize;
    let mut confirmed_tx_count = 0usize;
    let mut tx_serial = 0usize;
    let mut generator = SyntheticRawTxFactory::new();
    let mut rng = StageRng::new(0x5eed_f00d_cafe_babe);

    let focus_bucket_start =
        (config.base_unix_time / config.bucket_seconds) * config.bucket_seconds;

    for user_index in 0..config.user_count {
        let total_input_zat = build_mock_balance(&mut rng, &mut residuals);
        let observed_at = if user_index < 28 {
            focus_bucket_start + rng.range_i64(0, config.bucket_seconds)
        } else {
            let bucket_back = 1 + rng.range_i64(0, 11);
            focus_bucket_start - (bucket_back * config.bucket_seconds)
                + rng.range_i64(0, config.bucket_seconds)
        };
        let is_pending = user_index < 28 || user_index % 5 == 0;
        let user_plan = policy.plan_for_total(total_input_zat, observed_at)?;

        for planned_tx in &user_plan.transactions {
            let raw = generator.raw_transaction(planned_tx.net_amount_zat, tx_serial)?;
            tx_serial += 1;
            if is_pending {
                if state
                    .ingest_mempool_raw(raw, parse_config, &mempool_config, observed_at)
                    .is_some()
                {
                    pending_tx_count += 1;
                }
            } else {
                let parsed = parse_raw_transaction(&raw.data, parse_config)?.ok_or(
                    StagedScenarioError::SyntheticTxMissingMigration(planned_tx.net_amount_zat),
                )?;
                recent_confirmed.push(ObservedMigrationTx::new(
                    parsed.txid,
                    parsed.migration_amount_zat,
                    observed_at,
                    crate::privacy::time_bucket(observed_at, config.bucket_seconds),
                    ObservationSource::Confirmed {
                        height: 2_800_000 + user_index as u64,
                    },
                ));
                confirmed_tx_count += 1;
            }
        }
    }

    state.replace_recent_confirmed(recent_confirmed);

    Ok(StagedScenario {
        config,
        policy,
        plan,
        state,
        pending_tx_count,
        confirmed_tx_count,
        focus_residual_zat,
    })
}

fn build_mock_balance(rng: &mut StageRng, residuals: &mut HashSet<i64>) -> i64 {
    let whole_zec = sample_heavy_tailed_whole_zec(rng);
    let residual = sample_unique_residual(rng, residuals);
    (whole_zec * ZATOSHIS_PER_ZEC) + residual + VIZOR_PREP_FEE_ZAT
}

fn sample_heavy_tailed_whole_zec(rng: &mut StageRng) -> i64 {
    match rng.range_i64(0, 100) {
        0..=54 => 1 + rng.range_i64(0, 8),
        55..=84 => 8 + rng.range_i64(0, 25),
        85..=96 => 32 + rng.range_i64(0, 120),
        _ => 150 + rng.range_i64(0, 850),
    }
}

fn sample_unique_residual(rng: &mut StageRng, residuals: &mut HashSet<i64>) -> i64 {
    loop {
        let candidate = 20_000 + rng.range_i64(0, ZATOSHIS_PER_ZEC - 40_000);
        if residuals.insert(candidate) {
            return candidate;
        }
    }
}

struct SyntheticRawTxFactory {
    runner: TestRunner,
    templates: HashMap<i64, OrchardBundle<OrchardAuthorized, ZatBalance>>,
}

impl SyntheticRawTxFactory {
    fn new() -> Self {
        Self {
            runner: TestRunner::deterministic(),
            templates: HashMap::new(),
        }
    }

    fn raw_transaction(
        &mut self,
        amount_zat: i64,
        serial: usize,
    ) -> Result<RawTransaction, StagedScenarioError> {
        let target_value_balance = ZatBalance::from_i64(amount_zat)
            .map_err(|_| StagedScenarioError::BalanceRange(amount_zat))?;
        let bundle = if let Some(bundle) = self.templates.get(&amount_zat) {
            bundle.clone()
        } else {
            let strategy = orchard_testing::arb_bundle_for_version(TxVersion::V5);
            let mut template = None;
            for _ in 0..256 {
                let maybe_bundle = strategy.new_tree(&mut self.runner).unwrap().current();
                let Some(bundle) = maybe_bundle else {
                    continue;
                };
                let bundle = bundle
                    .try_map_value_balance::<_, (), _>(|_| Ok(target_value_balance))
                    .unwrap();
                template = Some(bundle);
                break;
            }

            let template =
                template.ok_or(StagedScenarioError::TxGenerationExhausted(amount_zat))?;
            self.templates.insert(amount_zat, template.clone());
            template
        };
        let tx = TransactionData::<Authorized>::from_parts(
            TxVersion::V5,
            BranchId::Nu6_2,
            serial as u32,
            1u32.into(),
            None,
            None,
            None,
            Some(bundle),
        )
        .freeze()
        .unwrap();
        let mut bytes = Vec::new();
        tx.write(&mut bytes)
            .map_err(StagedScenarioError::TransactionWrite)?;

        Ok(RawTransaction {
            data: bytes,
            height: if serial % 2 == 0 { 0 } else { 2_999_999 },
        })
    }
}

struct StageRng {
    state: u64,
}

impl StageRng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.state
    }

    fn range_i64(&mut self, start: i64, width: i64) -> i64 {
        start + (self.next_u64() % width as u64) as i64
    }
}
