//! rawroute rules check|test|bench — agent-friendly rule tooling (slice 0: check).
use rawroute_core::RoutingContext;
use rawroute_rules::RuleEngine;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("rules") => rules(&args[2..]),
        _ => {
            eprintln!("usage: rawroute-cli rules check|bench <rule.js> [fixture.json]");
            std::process::exit(2);
        }
    }
}

fn rules(args: &[String]) -> anyhow::Result<()> {
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let path = args
        .get(1)
        .ok_or_else(|| anyhow::anyhow!("missing rule file"))?;
    let source = std::fs::read_to_string(path)?;
    let engine = RuleEngine::load(&source)?;
    let fixture = args
        .get(2)
        .map(|p| std::fs::read_to_string(p))
        .transpose()?
        .unwrap_or_else(|| include_str!("../../../fixtures/routing.json").to_string());
    let ctx: RoutingContext = serde_json::from_str(&fixture)?;
    match cmd {
        "check" => {
            let decision = engine.route(&ctx)?;
            println!(
                "ok version={} decision={}",
                engine.version_hash,
                serde_json::to_string(&decision)?
            );
        }
        "bench" => {
            let n = 10_000;
            let start = Instant::now();
            for _ in 0..n {
                std::hint::black_box(engine.route(&ctx)?);
            }
            let per = start.elapsed() / n;
            println!("bench n={n} avg={per:?} version={}", engine.version_hash);
        }
        _ => anyhow::bail!("unknown rules command: {cmd}"),
    }
    Ok(())
}
