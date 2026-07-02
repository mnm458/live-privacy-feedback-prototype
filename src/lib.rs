//! Portable privacy feedback for Orchard migration to Ironwood.
//!
//! This crate is intentionally additive and read-only. It consumes:
//! - a user migration plan expressed as net Orchard-outflow amounts,
//! - raw mempool transactions from `GetMempoolStream`,
//! - a recent confirmed-history window loaded from a lightwallet gRPC endpoint.
//!
//! It then computes a live anonymity read keyed on exact `(net_amount_zat, time_bucket)`
//! collisions. A singleton is reported as "uniquely linkable"; this crate does not attempt
//! to identify users.

pub mod mempool;
pub mod parse;
pub mod plan;
pub mod privacy;
pub mod staged;
pub mod types;

pub use mempool::{
    LightwalletClient, MempoolConfig, MempoolError, ObservedState, connect_lightwalletd,
    fetch_recent_confirmed,
};
pub use parse::{
    ParseConfig, ParseError, ParsedMigrationTx, classify_old_orchard_outflow, parse_raw_transaction,
};
pub use plan::{
    DenominationPolicy, MigrationPlan, PlanError, PlanTxKind, PlannedMigrationTx,
    VIZOR_MAX_PREPARED_NOTES_PER_RUN, VIZOR_MIGRATION_FEE_ZAT, VIZOR_MINIMUM_OUTPUT_ZAT,
    VIZOR_PREP_FEE_ZAT, ZATOSHIS_PER_ZEC,
};
pub use privacy::{PlanPrivacyFeedback, PlannedTxFeedback, evaluate_plan, time_bucket};
pub use staged::{
    StagedScenario, StagedScenarioConfig, StagedScenarioError, build_staged_scenario,
};
pub use types::{ObservationSource, ObservedKey, ObservedMigrationTx};
