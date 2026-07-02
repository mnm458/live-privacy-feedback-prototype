use std::collections::HashMap;

use crate::{
    plan::{MigrationPlan, PlanTxKind},
    types::{ObservedKey, ObservedMigrationTx},
};

#[must_use]
pub fn time_bucket(unix_time: i64, bucket_seconds: i64) -> i64 {
    debug_assert!(bucket_seconds > 0);
    unix_time.div_euclid(bucket_seconds)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlannedTxFeedback {
    pub net_amount_zat: i64,
    pub time_bucket: i64,
    pub anonymity_set: usize,
    pub is_singleton: bool,
    pub is_residual: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanPrivacyFeedback {
    pub per_tx: Vec<PlannedTxFeedback>,
    pub singleton_count: usize,
    pub total_count: usize,
    pub singleton_rate_by_count: f64,
    pub singleton_rate_by_value: f64,
}

impl PlanPrivacyFeedback {
    #[must_use]
    pub fn plain_summary(&self) -> String {
        let blended = self.total_count.saturating_sub(self.singleton_count);
        let residual = self
            .per_tx
            .iter()
            .find(|entry| entry.is_residual)
            .map(|entry| {
                if entry.is_singleton {
                    format!(
                        "Your residual of {} zatoshis is currently uniquely linkable.",
                        entry.net_amount_zat
                    )
                } else {
                    format!(
                        "Your residual of {} zatoshis currently blends with {} observed transactions.",
                        entry.net_amount_zat, entry.anonymity_set
                    )
                }
            })
            .unwrap_or_else(|| "There is no residual in the current plan.".to_owned());

        format!(
            "{blended} of {} planned migration transactions currently blend with others. {residual} This is a live snapshot, not a guarantee.",
            self.total_count
        )
    }
}

#[must_use]
pub fn evaluate_plan(
    plan: &MigrationPlan,
    observed: &[ObservedMigrationTx],
    bucket_seconds: i64,
) -> PlanPrivacyFeedback {
    let mut counts: HashMap<ObservedKey, usize> = HashMap::new();
    for tx in observed {
        *counts.entry(tx.key.clone()).or_default() += 1;
    }

    let mut singleton_count = 0usize;
    let mut singleton_value = 0i64;
    let mut total_value = 0i64;
    let per_tx = plan
        .transactions
        .iter()
        .map(|planned| {
            let key = ObservedKey {
                net_amount_zat: planned.net_amount_zat,
                time_bucket: time_bucket(plan.plan_unix_time, bucket_seconds),
            };
            let anonymity_set = counts.get(&key).copied().unwrap_or(0) + 1;
            let is_singleton = anonymity_set == 1;

            total_value += planned.net_amount_zat;
            if is_singleton {
                singleton_count += 1;
                singleton_value += planned.net_amount_zat;
            }

            PlannedTxFeedback {
                net_amount_zat: planned.net_amount_zat,
                time_bucket: key.time_bucket,
                anonymity_set,
                is_singleton,
                is_residual: matches!(planned.kind, PlanTxKind::Residual),
            }
        })
        .collect::<Vec<_>>();

    let total_count = plan.transactions.len();
    let singleton_rate_by_count = if total_count == 0 {
        0.0
    } else {
        singleton_count as f64 / total_count as f64
    };
    let singleton_rate_by_value = if total_value == 0 {
        0.0
    } else {
        singleton_value as f64 / total_value as f64
    };

    PlanPrivacyFeedback {
        per_tx,
        singleton_count,
        total_count,
        singleton_rate_by_count,
        singleton_rate_by_value,
    }
}
