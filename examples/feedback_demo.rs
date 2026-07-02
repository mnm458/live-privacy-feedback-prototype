use clap::Parser;
use migration_privacy_feedback::{
    DenominationPolicy, MempoolConfig, MigrationPlan, ObservedState, ParseConfig, PlanTxKind,
    connect_lightwalletd, evaluate_plan, fetch_recent_confirmed,
    mempool::{open_mempool_stream, unix_now},
};
use tracing::{info, warn};

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    endpoint: String,
    #[arg(long, default_value_t = 300)]
    bucket_seconds: i64,
    #[arg(long, default_value_t = 20)]
    recent_blocks: u64,
    #[arg(long, default_value_t = 1800)]
    pending_ttl_seconds: u64,
    #[arg(long, value_delimiter = ',')]
    denominations: Vec<i64>,
    #[arg(long, value_delimiter = ',')]
    plan_amounts: Vec<i64>,
    #[arg(long)]
    total_amount: Option<i64>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("migration_privacy_feedback=info".parse()?),
        )
        .init();

    let args = Args::parse();
    let now = unix_now();
    let policy = DenominationPolicy::new(if args.denominations.is_empty() {
        vec![100_000_000, 50_000_000, 10_000_000]
    } else {
        args.denominations.clone()
    });
    let plan = if !args.plan_amounts.is_empty() {
        MigrationPlan::from_amounts(
            args.plan_amounts.clone(),
            policy.standard_denominations(),
            now,
        )
    } else {
        policy.plan_for_total(args.total_amount.unwrap_or_default(), now)?
    };

    let config = MempoolConfig {
        bucket_seconds: args.bucket_seconds,
        pending_ttl: std::time::Duration::from_secs(args.pending_ttl_seconds),
    };
    let parse_config = ParseConfig::default();
    let mut state = ObservedState::new();
    let mut client = connect_lightwalletd(&args.endpoint).await?;

    loop {
        let recent = fetch_recent_confirmed(
            &mut client,
            args.recent_blocks,
            parse_config,
            &config,
            unix_now(),
        )
        .await?;
        state.replace_recent_confirmed(recent);
        render_feedback(&plan, &state, &config);

        info!("Subscribing to GetMempoolStream");
        let mut stream = open_mempool_stream(&mut client).await?;
        while let Some(raw) = stream.message().await? {
            let now = unix_now();
            state.expire_pending(now, &config);
            if let Some(observed) = state.ingest_mempool_raw(raw, parse_config, &config, now) {
                info!(
                    txid = observed.txid,
                    amount_zat = observed.net_amount_zat,
                    "Observed pending Orchard migration candidate"
                );
                render_feedback(&plan, &state, &config);
            } else {
                warn!("Ignored non-migration or malformed mempool transaction");
            }
        }

        info!("Mempool stream closed; refreshing recent confirmed history");
    }
}

fn render_feedback(plan: &MigrationPlan, state: &ObservedState, config: &MempoolConfig) {
    let feedback = evaluate_plan(plan, &state.observed(), config.bucket_seconds);

    println!();
    println!("Migration privacy feedback");
    println!("==========================");
    for entry in &feedback.per_tx {
        let kind = match entry.is_residual {
            true => "residual",
            false => "denomination",
        };
        let status = if entry.is_singleton {
            "uniquely linkable"
        } else {
            "blended"
        };
        println!(
            "- {kind}: {} zatoshis | anonymity set {} | {status}",
            entry.net_amount_zat, entry.anonymity_set
        );
    }
    println!("{}", feedback.plain_summary());
    if feedback
        .per_tx
        .iter()
        .any(|entry| entry.is_residual && entry.is_singleton)
    {
        println!("Residual alert: the residual chunk is currently uniquely linkable.");
    }

    let residual_count = plan
        .transactions
        .iter()
        .filter(|tx| matches!(tx.kind, PlanTxKind::Residual))
        .count();
    println!(
        "Observed set: {} pending/recent transactions | plan txs: {} | residual txs: {} | singleton txs: {}",
        state.observed().len(),
        feedback.total_count,
        residual_count,
        feedback.singleton_count
    );
}
