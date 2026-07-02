use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ObservedKey {
    pub net_amount_zat: i64,
    pub time_bucket: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObservationSource {
    PendingMempool,
    Confirmed { height: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedMigrationTx {
    pub txid: String,
    pub net_amount_zat: i64,
    pub observed_at: i64,
    pub key: ObservedKey,
    pub source: ObservationSource,
}

impl ObservedMigrationTx {
    #[must_use]
    pub fn new(
        txid: String,
        net_amount_zat: i64,
        observed_at: i64,
        time_bucket: i64,
        source: ObservationSource,
    ) -> Self {
        Self {
            txid,
            net_amount_zat,
            observed_at,
            key: ObservedKey {
                net_amount_zat,
                time_bucket,
            },
            source,
        }
    }

    #[must_use]
    pub fn is_pending(&self) -> bool {
        matches!(self.source, ObservationSource::PendingMempool)
    }
}

impl fmt::Display for ObservationSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ObservationSource::PendingMempool => f.write_str("pending"),
            ObservationSource::Confirmed { height } => write!(f, "confirmed@{height}"),
        }
    }
}
