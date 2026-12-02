//! janus-vault entry point.
//!
//!   janus-vault serve                       gRPC server (default)
//!   janus-vault check --decree F --proposal F [...] [--mock-chain F | --rpc-env NAME] [--config F]
//!                                           offline harness used by test-suite/: register one decree,
//!                                           verify proposals, print JSON. ALWAYS verify-only: it can
//!                                           never sign or send (DisabledSettler is hard-wired).
//!                                           `--assume-part1-confirmed` marks a confirmed part 1 as
//!                                           CONFIRMED after the receipt, so a follow-up part 2 can
//!                                           be exercised without a real settler (harness only).
//!   janus-vault probe [--rpc-env NAME]      read-only: chain id, USDC code size, decimals()

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use janus_vault::chain::{AlloyChainReader, ChainReader, MockChain, QuorumChainReader, UnavailableChain};
use janus_vault::config::JanusConfig;
use janus_vault::grpc::JanusService;
use janus_vault::ledger::Ledger;
use janus_vault::pb::janus_server::JanusServer;
use janus_vault::pb::{Receipt, RejectionReason, SettlementStatus};
use janus_vault::settlement::{AlloySettler, DisabledSettler, Settler};
use janus_vault::symmetry::USDC_ARBITRUM_SEPOLIA;
use janus_vault::vault::{reconcile_startup, system_clock, Vault};

type BoxErr = Box<dyn std::error::Error>;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn flags(args: &[String], name: &str) -> Vec<String> {
    args.windows(2).filter(|w| w[0] == name).map(|w| w[1].clone()).collect()
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn load_cfg(args: &[String]) -> Result<JanusConfig, BoxErr> {
    let path = flag(args, "--config")
        .or_else(|| std::env::var("JANUS_CONFIG").ok())
        .map(PathBuf::from)
        .unwrap_or_else(|| "config/janus.toml".into());
    Ok(JanusConfig::load(Some(&path))?)
}

fn reason_name(v: i32) -> &'static str {
    RejectionReason::try_from(v).map(|r| r.as_str_name()).unwrap_or("UNKNOWN")
}

fn receipt_json(r: &Receipt) -> serde_json::Value {
    let sym = r.symmetry.clone().unwrap_or_default();
    json!({
        "status": SettlementStatus::try_from(r.status).map(|s| s.as_str_name()).unwrap_or("UNKNOWN"),
        "reason": reason_name(r.reason),
        "symmetry_ok": sym.ok,
        "onchain_checked": sym.onchain_checked,
        "failed_checks": sym.checks.iter().filter(|c| !c.passed).map(|c| format!("{}={}", c.name, reason_name(c.reason))).collect::<Vec<_>>(),
        "checks_run": sym.checks.len(),
        "tx_hash": if r.tx_hash.is_empty() { serde_json::Value::Null } else { json!(r.tx_hash) },
        "amount_sent_units": r.amount_units,
        "message": r.message,
    })
}

fn chain_from_args(args: &[String], cfg: &JanusConfig) -> Result<Arc<dyn ChainReader>, BoxErr> {
    if let Some(f) = flag(args, "--mock-chain") {
        return Ok(Arc::new(MockChain::from_json(&std::fs::read_to_string(f)?)?));
    }
    let envs = if let Some(one) = flag(args, "--rpc-env") { vec![one] } else { cfg.rpc_url_envs.clone() };
    let mut readers: Vec<Arc<dyn ChainReader>> = vec![];
    for env in &envs {
        match AlloyChainReader::from_env(env) {
            Ok(r) => readers.push(Arc::new(r)),
            Err(e) => readers.push(Arc::new(UnavailableChain { reason: e })),
        }
    }
    let quorum = cfg.quorum.min(readers.len().max(1));
    Ok(Arc::new(QuorumChainReader::new(readers, quorum)?))
}

async fn check(args: &[String]) -> Result<(), BoxErr> {
    let cfg = match flag(args, "--config") {
        Some(_) => load_cfg(args)?,
        None => JanusConfig::default(),
    };
    let chain = chain_from_args(args, &cfg)?;
    // Hard-wired: the check harness can never sign or broadcast.
    let settler: Arc<dyn Settler> = Arc::new(DisabledSettler { reason: "check harness is verify-only".into() });
    let ledger = Ledger::open_memory().await?;
    let vault = Vault::new(cfg, chain.clone(), settler, system_clock(), ledger);
    let decree = std::fs::read(flag(args, "--decree").ok_or("--decree required")?)?;
    let reg = vault.register_decree_bytes(&decree).await;
    let assume = has(args, "--assume-part1-confirmed");
    let mut receipts = vec![];
    for p in flags(args, "--proposal") {
        let raw = std::fs::read(&p)?;
        receipts.push(receipt_json(&vault.verify_and_settle_bytes(&raw).await));
        if assume {
            vault.assume_part1_confirmed().await;
        }
    }
    println!("{}", serde_json::to_string_pretty(&json!({
        "chain": chain.describe(),
        "register": {"accepted": reg.accepted, "reason": reason_name(reg.reason), "message": reg.message},
        "receipts": receipts,
    }))?);
    Ok(())
}

async fn probe(args: &[String]) -> Result<(), BoxErr> {
    let env = flag(args, "--rpc-env").unwrap_or_else(|| "ARB_SEPOLIA_RPC_URL".into());
    let r = AlloyChainReader::from_env(&env)?;
    let out = tokio::time::timeout(Duration::from_secs(10), async {
        let id = r.chain_id().await?;
        let code = r.code_len(USDC_ARBITRUM_SEPOLIA).await?;
        let dec = r.erc20_decimals(USDC_ARBITRUM_SEPOLIA).await?;
        Ok::<_, janus_vault::chain::ChainError>((id, code, dec))
    }).await.map_err(|_| "probe timed out")??;
    println!("{}", json!({"chain_id": out.0, "usdc": format!("{USDC_ARBITRUM_SEPOLIA}"), "usdc_code_bytes": out.1, "usdc_decimals": out.2}));
    Ok(())
}

async fn serve(args: &[String]) -> Result<(), BoxErr> {
    let cfg = load_cfg(args)?;
    let mock = std::env::var("JANUS_MOCK_CHAIN").ok().filter(|v| !v.is_empty());
    let chain: Arc<dyn ChainReader> = match &mock {
        Some(f) => Arc::new(MockChain::from_json(&std::fs::read_to_string(f)?)?),
        None => {
            let mut readers: Vec<Arc<dyn ChainReader>> = vec![];
            for env in &cfg.rpc_url_envs {
                match AlloyChainReader::from_env(env) {
                    Ok(r) => readers.push(Arc::new(r)),
                    Err(e) => {
                        tracing::warn!("{e}: every proposal will be rejected ONCHAIN_RPC_UNAVAILABLE (fail closed)");
                        readers.push(Arc::new(UnavailableChain { reason: e }));
                    }
                }
            }
            Arc::new(QuorumChainReader::new(readers, cfg.quorum)?)
        }
    };
    let settler: Arc<dyn Settler> = if !cfg.settlement_enabled {
        Arc::new(DisabledSettler { reason: "settlement_enabled = false".into() })
    } else if !chain.is_real() {
        Arc::new(DisabledSettler { reason: "no real RPC (mock/unavailable chain): settlement refused".into() })
    } else {
        match AlloySettler::from_env(
            &cfg.signer_key_env,
            Duration::from_secs(cfg.receipt_timeout_secs),
            Duration::from_millis(cfg.rpc_timeout_ms),
            cfg.min_gas_wei,
            chain.clone(),
        ) {
            Ok(s) => Arc::new(s),
            Err(e) => {
                tracing::warn!("settlement_enabled but signer unavailable: {e}; running verify-only");
                Arc::new(DisabledSettler { reason: e })
            }
        }
    };
    tracing::info!(chains = ?cfg.allowed_chain_ids, chain = %chain.describe(), settler = %settler.describe(), db = %cfg.db_path, "JANUS starting on {}", cfg.listen_addr);
    let addr = cfg.listen_addr.parse()?;
    if let Some(dir) = std::path::Path::new(&cfg.db_path).parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let ledger = Ledger::open(&cfg.db_path).await?;
    // Fix 4: prune on open, then at most once per interval.
    let pruned = ledger.prune_expired_nonces(chrono::Utc::now().timestamp()).await?;
    if pruned > 0 {
        tracing::info!(pruned, "used_nonce pruned on startup");
    }
    let vault = Arc::new(Vault::new(cfg.clone(), chain, settler, system_clock(), ledger));
    // Fix 2: reconcile on startup and periodically.
    reconcile_startup(&vault).await;
    {
        let v = vault.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(v.config().reconcile_interval_secs));
            tick.tick().await; // first tick fires immediately; skip
            loop {
                tick.tick().await;
                let n = v.reconcile_once().await;
                if n > 0 {
                    tracing::info!(count = n, "reconciler: resolved parts");
                }
            }
        });
    }
    // Fix 4: periodic prune.
    {
        let v = vault.clone();
        let every = v.config().prune_interval_secs;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(every));
            tick.tick().await;
            loop {
                tick.tick().await;
                let now = chrono::Utc::now().timestamp();
                match v.prune_nonces(now).await {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(pruned = n, "used_nonce pruned"),
                    Err(e) => tracing::warn!("prune: {e}"),
                }
            }
        });
    }
    tonic::transport::Server::builder()
        .add_service(JanusServer::new(JanusService { vault }))
        .serve(addr)
        .await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), BoxErr> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => check(&args).await,
        Some("probe") => probe(&args).await,
        Some("serve") | None => serve(&args).await,
        Some(other) => Err(format!("unknown command {other}").into()),
    }
}
