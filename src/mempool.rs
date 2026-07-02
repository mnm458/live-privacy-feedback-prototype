use std::{
    collections::{HashMap, HashSet},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::TryStreamExt;
use thiserror::Error;
use tracing::warn;
use zcash_client_backend::proto::service::{
    self, BlockId, BlockRange, ChainSpec, Empty, RawTransaction, TxFilter,
    compact_tx_streamer_client::CompactTxStreamerClient,
};
use zcash_protocol::consensus::BlockHeight;

use crate::{
    parse::{ParseConfig, ParseError, parse_raw_transaction},
    privacy::time_bucket,
    types::{ObservationSource, ObservedMigrationTx},
};

pub type LightwalletClient = CompactTxStreamerClient<tonic::transport::Channel>;

#[derive(Clone, Debug)]
pub struct MempoolConfig {
    pub bucket_seconds: i64,
    pub pending_ttl: Duration,
}

impl Default for MempoolConfig {
    fn default() -> Self {
        Self {
            bucket_seconds: 300,
            pending_ttl: Duration::from_secs(30 * 60),
        }
    }
}

#[derive(Debug, Error)]
pub enum MempoolError {
    #[error("grpc status error: {0}")]
    GrpcStatus(#[from] tonic::Status),
    #[error("transport error: {0}")]
    Transport(#[from] tonic::transport::Error),
}

#[derive(Clone, Debug, Default)]
pub struct ObservedState {
    pending: HashMap<String, ObservedMigrationTx>,
    recent_confirmed: Vec<ObservedMigrationTx>,
}

impl ObservedState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ingest_mempool_raw(
        &mut self,
        raw: RawTransaction,
        parse_config: ParseConfig,
        config: &MempoolConfig,
        received_at: i64,
    ) -> Option<ObservedMigrationTx> {
        match parse_raw_transaction(&raw.data, parse_config) {
            Ok(Some(parsed)) => {
                let observed = ObservedMigrationTx::new(
                    parsed.txid.clone(),
                    parsed.migration_amount_zat,
                    received_at,
                    time_bucket(received_at, config.bucket_seconds),
                    ObservationSource::PendingMempool,
                );
                self.pending.insert(parsed.txid, observed.clone());
                Some(observed)
            }
            Ok(None) => None,
            Err(err) => {
                warn!("Skipping malformed or unsupported mempool transaction: {err}");
                None
            }
        }
    }

    pub fn replace_recent_confirmed(&mut self, recent_confirmed: Vec<ObservedMigrationTx>) {
        let confirmed_txids = recent_confirmed
            .iter()
            .map(|tx| tx.txid.clone())
            .collect::<HashSet<_>>();
        self.pending
            .retain(|txid, _| !confirmed_txids.contains(txid));
        self.recent_confirmed = recent_confirmed;
    }

    pub fn expire_pending(&mut self, now: i64, config: &MempoolConfig) {
        let ttl_secs = config.pending_ttl.as_secs() as i64;
        self.pending
            .retain(|_, entry| now.saturating_sub(entry.observed_at) <= ttl_secs);
    }

    #[must_use]
    pub fn observed(&self) -> Vec<ObservedMigrationTx> {
        let mut observed = self.pending.values().cloned().collect::<Vec<_>>();
        observed.extend(self.recent_confirmed.iter().cloned());
        observed
    }
}

pub async fn connect_lightwalletd(endpoint: &str) -> Result<LightwalletClient, MempoolError> {
    Ok(LightwalletClient::connect(endpoint.to_owned()).await?)
}

pub async fn fetch_recent_confirmed(
    client: &mut LightwalletClient,
    lookback_blocks: u64,
    parse_config: ParseConfig,
    config: &MempoolConfig,
    now: i64,
) -> Result<Vec<ObservedMigrationTx>, MempoolError> {
    let latest = client.get_latest_block(ChainSpec {}).await?.into_inner();
    let end_height = latest.height;
    let start_height = end_height.saturating_sub(lookback_blocks);

    let request = BlockRange {
        start: Some(BlockId {
            height: start_height,
            hash: Vec::new(),
        }),
        end: Some(BlockId {
            height: end_height,
            hash: Vec::new(),
        }),
        pool_types: vec![service::PoolType::Orchard as i32],
    };

    let mut confirmed = Vec::new();
    let mut blocks = client.get_block_range(request).await?.into_inner();
    while let Some(block) = blocks.try_next().await? {
        let block_height = block.height;
        let block_time = if block.time == 0 {
            now
        } else {
            i64::from(block.time)
        };

        for tx in block.vtx {
            if tx.actions.is_empty() {
                continue;
            }

            let raw = client
                .get_transaction(TxFilter {
                    block: None,
                    index: 0,
                    hash: tx.txid.clone(),
                })
                .await?
                .into_inner();

            match parse_raw_transaction(&raw.data, parse_config) {
                Ok(Some(parsed)) => confirmed.push(ObservedMigrationTx::new(
                    parsed.txid,
                    parsed.migration_amount_zat,
                    block_time,
                    time_bucket(block_time, config.bucket_seconds),
                    ObservationSource::Confirmed {
                        height: block_height,
                    },
                )),
                Ok(None) => {}
                Err(ParseError::UnsupportedVersion) => {
                    warn!(
                        "Skipping unsupported confirmed transaction version in recent-history window"
                    );
                }
                Err(err) => warn!("Skipping malformed confirmed transaction: {err}"),
            }
        }
    }

    Ok(confirmed)
}

#[must_use]
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[must_use]
pub fn best_tip_pending_height(raw: &RawTransaction) -> Option<BlockHeight> {
    BlockHeight::try_from(raw.height).ok()
}

pub async fn open_mempool_stream(
    client: &mut LightwalletClient,
) -> Result<tonic::Streaming<RawTransaction>, MempoolError> {
    Ok(client.get_mempool_stream(Empty {}).await?.into_inner())
}
