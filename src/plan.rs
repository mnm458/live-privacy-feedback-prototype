use std::{error::Error, fmt};

pub const ZATOSHIS_PER_ZEC: i64 = 100_000_000;
pub const VIZOR_PREP_FEE_ZAT: i64 = 10_000;
pub const VIZOR_MIGRATION_FEE_ZAT: i64 = 10_000;
pub const VIZOR_MINIMUM_OUTPUT_ZAT: i64 = 1;
pub const VIZOR_MAX_PREPARED_NOTES_PER_RUN: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanTxKind {
    StandardDenomination,
    Residual,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedMigrationTx {
    pub net_amount_zat: i64,
    pub kind: PlanTxKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationPlan {
    pub plan_unix_time: i64,
    pub transactions: Vec<PlannedMigrationTx>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DenominationPolicy {
    standard_denominations: Vec<i64>,
    prep_fee_zat: i64,
    migration_fee_zat: i64,
    minimum_output_zat: i64,
    max_prepared_notes_per_run: usize,
    use_vizor_greedy_split: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    IntegerOverflow,
    UnsupportedDenomination(i64),
    ExceedsPreparedNoteLimit { count: usize, limit: usize },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IntegerOverflow => {
                f.write_str("integer overflow while building the migration plan")
            }
            Self::UnsupportedDenomination(value) => write!(
                f,
                "unsupported denomination {value}; Vizor-style splits must use whole-ZEC powers of ten"
            ),
            Self::ExceedsPreparedNoteLimit { count, limit } => write!(
                f,
                "migration plan would create {count} prepared notes, above the {limit} note limit"
            ),
        }
    }
}

impl Error for PlanError {}

impl DenominationPolicy {
    #[must_use]
    pub fn new(mut standard_denominations: Vec<i64>) -> Self {
        standard_denominations.sort_unstable_by(|a, b| b.cmp(a));
        Self {
            standard_denominations,
            prep_fee_zat: 0,
            migration_fee_zat: 0,
            minimum_output_zat: 1,
            max_prepared_notes_per_run: usize::MAX,
            use_vizor_greedy_split: false,
        }
    }

    #[must_use]
    pub fn vizor_default() -> Self {
        Self {
            standard_denominations: vec![
                1_000 * ZATOSHIS_PER_ZEC,
                100 * ZATOSHIS_PER_ZEC,
                10 * ZATOSHIS_PER_ZEC,
                ZATOSHIS_PER_ZEC,
            ],
            prep_fee_zat: VIZOR_PREP_FEE_ZAT,
            migration_fee_zat: VIZOR_MIGRATION_FEE_ZAT,
            minimum_output_zat: VIZOR_MINIMUM_OUTPUT_ZAT,
            max_prepared_notes_per_run: VIZOR_MAX_PREPARED_NOTES_PER_RUN,
            use_vizor_greedy_split: true,
        }
    }

    #[must_use]
    pub fn standard_denominations(&self) -> &[i64] {
        &self.standard_denominations
    }

    #[must_use]
    pub fn prep_fee_zat(&self) -> i64 {
        self.prep_fee_zat
    }

    #[must_use]
    pub fn migration_fee_zat(&self) -> i64 {
        self.migration_fee_zat
    }

    #[must_use]
    pub fn minimum_output_zat(&self) -> i64 {
        self.minimum_output_zat
    }

    #[must_use]
    pub fn max_prepared_notes_per_run(&self) -> usize {
        self.max_prepared_notes_per_run
    }

    pub fn plan_for_total(
        &self,
        total_amount_zat: i64,
        plan_unix_time: i64,
    ) -> Result<MigrationPlan, PlanError> {
        if self.use_vizor_greedy_split {
            self.plan_vizor_total(total_amount_zat, plan_unix_time)
        } else {
            Ok(self.plan_generic_total(total_amount_zat, plan_unix_time))
        }
    }

    fn plan_generic_total(&self, total_amount_zat: i64, plan_unix_time: i64) -> MigrationPlan {
        let mut remaining = total_amount_zat.max(0);
        let mut transactions = Vec::new();

        for denomination in &self.standard_denominations {
            while remaining >= *denomination {
                transactions.push(PlannedMigrationTx {
                    net_amount_zat: *denomination,
                    kind: PlanTxKind::StandardDenomination,
                });
                remaining -= *denomination;
            }
        }

        if remaining > 0 {
            transactions.push(PlannedMigrationTx {
                net_amount_zat: remaining,
                kind: PlanTxKind::Residual,
            });
        }

        MigrationPlan {
            plan_unix_time,
            transactions,
        }
    }

    fn plan_vizor_total(
        &self,
        total_amount_zat: i64,
        plan_unix_time: i64,
    ) -> Result<MigrationPlan, PlanError> {
        if total_amount_zat <= self.prep_fee_zat {
            return Ok(MigrationPlan {
                plan_unix_time,
                transactions: Vec::new(),
            });
        }

        let available = total_amount_zat
            .checked_sub(self.prep_fee_zat)
            .ok_or(PlanError::IntegerOverflow)?;
        let whole_zec_amount = available / ZATOSHIS_PER_ZEC;
        let remainder = available % ZATOSHIS_PER_ZEC;
        let mut remaining_whole = whole_zec_amount
            .checked_mul(ZATOSHIS_PER_ZEC)
            .ok_or(PlanError::IntegerOverflow)?;
        let mut transactions = Vec::new();

        for denomination in &self.standard_denominations {
            if *denomination <= 0 || denomination.rem_euclid(ZATOSHIS_PER_ZEC) != 0 {
                return Err(PlanError::UnsupportedDenomination(*denomination));
            }

            while remaining_whole >= *denomination {
                transactions.push(PlannedMigrationTx {
                    net_amount_zat: *denomination,
                    kind: PlanTxKind::StandardDenomination,
                });
                remaining_whole -= *denomination;
            }
        }

        if remaining_whole != 0 {
            return Err(PlanError::UnsupportedDenomination(remaining_whole));
        }

        let migratable_residual_threshold = self
            .migration_fee_zat
            .checked_add(self.minimum_output_zat)
            .ok_or(PlanError::IntegerOverflow)?;

        if remainder > migratable_residual_threshold {
            transactions.push(PlannedMigrationTx {
                net_amount_zat: remainder,
                kind: PlanTxKind::Residual,
            });
        }

        if transactions.len() > self.max_prepared_notes_per_run {
            return Err(PlanError::ExceedsPreparedNoteLimit {
                count: transactions.len(),
                limit: self.max_prepared_notes_per_run,
            });
        }

        Ok(MigrationPlan {
            plan_unix_time,
            transactions,
        })
    }
}

impl MigrationPlan {
    #[must_use]
    pub fn from_amounts(
        amounts: impl IntoIterator<Item = i64>,
        standard_denominations: &[i64],
        plan_unix_time: i64,
    ) -> Self {
        let transactions = amounts
            .into_iter()
            .map(|net_amount_zat| PlannedMigrationTx {
                net_amount_zat,
                kind: if standard_denominations.contains(&net_amount_zat) {
                    PlanTxKind::StandardDenomination
                } else {
                    PlanTxKind::Residual
                },
            })
            .collect();

        Self {
            plan_unix_time,
            transactions,
        }
    }
}
