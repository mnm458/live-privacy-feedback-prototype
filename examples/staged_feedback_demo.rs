use migration_privacy_feedback::{PlanTxKind, StagedScenarioConfig, build_staged_scenario};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = StagedScenarioConfig::default();
    // Keep the staged demo quick enough for interactive use while still
    // exercising the full parse-and-feedback path.
    config.user_count = 24;

    println!("Building staged migration scenario...");
    let scenario = build_staged_scenario(config)?;
    println!("Scenario ready.");
    let feedback = scenario.feedback();

    println!("Migration privacy feedback (staged mock data)");
    println!("==============================================");
    println!(
        "This run uses staged/mock Orchard migration traffic modeled on denomination policy and a heavy-tailed balance distribution."
    );
    println!(
        "Pending traffic is injected through the real mempool raw-parse path. Recent confirmed traffic is synthesized as real raw v5 Orchard transactions and then parsed before evaluation."
    );

    println!();
    println!(
        "Observed staged set: {} pending txs + {} recent confirmed txs = {} total observed migrations",
        scenario.pending_tx_count,
        scenario.confirmed_tx_count,
        scenario.observed().len()
    );
    println!(
        "Modeled plan input: {} zatoshis",
        scenario.config.focus_user_input_zat
    );
    println!();
    println!("Per-chunk anonymity read");
    println!("------------------------");
    for entry in &feedback.per_tx {
        let kind = match entry.is_residual {
            true => "residual",
            false => "denomination",
        };
        let label = if entry.is_singleton {
            "uniquely linkable"
        } else {
            "blends with others"
        };
        println!(
            "- {kind}: {} zatoshis | anonymity set {} | {label}",
            entry.net_amount_zat, entry.anonymity_set
        );
    }

    println!();
    println!("Summary");
    println!("-------");
    println!("{}", feedback.plain_summary());
    println!(
        "Singleton rate: {:.1}% by count | {:.1}% by value",
        feedback.singleton_rate_by_count * 100.0,
        feedback.singleton_rate_by_value * 100.0
    );

    if let Some(residual) = scenario.focus_residual_zat {
        let flagged = feedback
            .per_tx
            .iter()
            .find(|entry| entry.net_amount_zat == residual && matches!(entry.is_residual, true))
            .map(|entry| entry.is_singleton)
            .unwrap_or(false);
        println!(
            "Residual flag: {} zatoshis is currently {} in the staged observed set.",
            residual,
            if flagged {
                "uniquely linkable"
            } else {
                "not uniquely linkable"
            }
        );
    }

    let standard_chunks = scenario
        .plan
        .transactions
        .iter()
        .filter(|entry| matches!(entry.kind, PlanTxKind::StandardDenomination))
        .count();
    println!(
        "Planned chunks: {} standard denomination txs + {} residual txs",
        standard_chunks,
        scenario
            .plan
            .transactions
            .len()
            .saturating_sub(standard_chunks)
    );

    Ok(())
}
