use std::io::Cursor;

use thiserror::Error;
use zcash_primitives::transaction::{Transaction, TxVersion};
use zcash_protocol::consensus::BranchId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParseConfig {
    pub v5_placeholder_branch: BranchId,
}

impl Default for ParseConfig {
    fn default() -> Self {
        Self {
            v5_placeholder_branch: BranchId::Nu5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedMigrationTx {
    pub txid: String,
    pub orchard_value_balance_zat: i64,
    pub migration_amount_zat: i64,
}

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("failed to read transaction version: {0}")]
    VersionRead(#[source] std::io::Error),
    #[error("unsupported transaction version for Orchard parsing")]
    UnsupportedVersion,
    #[error("failed to deserialize transaction: {0}")]
    TransactionRead(#[source] std::io::Error),
}

#[must_use]
pub fn classify_old_orchard_outflow(orchard_value_balance_zat: i64) -> Option<i64> {
    if orchard_value_balance_zat > 0 {
        Some(orchard_value_balance_zat)
    } else {
        None
    }
}

pub fn parse_raw_transaction(
    data: &[u8],
    config: ParseConfig,
) -> Result<Option<ParsedMigrationTx>, ParseError> {
    let version = TxVersion::read(Cursor::new(data)).map_err(ParseError::VersionRead)?;
    if !matches!(version, TxVersion::V5) {
        return Err(ParseError::UnsupportedVersion);
    }

    let tx = Transaction::read(Cursor::new(data), config.v5_placeholder_branch)
        .map_err(ParseError::TransactionRead)?;
    let Some(bundle) = tx.orchard_bundle() else {
        return Ok(None);
    };

    let orchard_value_balance_zat = i64::from(bundle.value_balance());
    let Some(migration_amount_zat) = classify_old_orchard_outflow(orchard_value_balance_zat) else {
        return Ok(None);
    };

    Ok(Some(ParsedMigrationTx {
        txid: tx.txid().to_string(),
        orchard_value_balance_zat,
        migration_amount_zat,
    }))
}
