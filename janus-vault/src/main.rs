//! janus-vault entry point.
//!
//!   janus-vault serve                       gRPC server (default)
//!   janus-vault check --decree F --proposal F [--proposal F ...] [--mock-chain F | --rpc-env NAME] [--config F]
//!                                           offline harness used by test-suite/: register one decree,
//!                                           verify proposals, print JSON. ALWAYS verify-only: it can
//!                                           never sign or send (DisabledSettler is hard-wired).
//!   janus-vault probe [--rpc-env NAME]      read-only: chain id, USDC code size, decimals()

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use janus_vault::chain::{AlloyChainReader, ChainReader, MockChain, UnavailableChain};
use janus_vault::config::JanusConfig;
use janus_vault::grpc::JanusService;
use janus_vault::ledger::Ledger;
use janus_vault::pb::janus_server::JanusServer;
use janus_vault::pb::{Receipt, RejectionReason, SettlementStatus};
use janus_vault::settlement::{AlloySettler, DisabledSettler, Settler};
use janus_vault::symmetry::USDC_ARBITRUM_SEPOLIA;
use janus_vault::vault::{system_clock, Vault};

type BoxErr = Box<dyn std::error::Error>;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn flags(args: &[String], name: &str) -> Vec<String> {
    args.windows(2).filter(|w| w[0] == name).map(|w| w[1].clone()).collect()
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
    let env = flag(args, "--rpc-env").unwrap_or_else(|| cfg.rpc_url_env.clone());
    Ok(match AlloyChainReader::from_env(&env) {
        Ok(r) => Arc::new(r),
        Err(e) => Arc::new(UnavailableChain { reason: e }),
    })
}

async fn check(args: &[String]) -> Result<(), BoxErr> {
    let cfg = match flag(args, "--config") {
        Some(_) => load_cfg(args)?,
        None => JanusConfig::default(),
    };
    let chain = chain_from_args(args, &cfg)?;
    // Hard-wired: the check harness can never sign or broadcast.
    let settler: Arc<dyn Settler> = Arc::new(DisabledSettler { reason: "check harness is verify-only".into() });
    // Hermetic ledger: in-memory, so the verify-only harness never touches the server's DB.
    let ledger = Ledger::open_memory()?;
    let vault = Vault::new(cfg, chain.clone(), settler, system_clock(), ledger);
    let decree = std::fs::read(flag(args, "--decree").ok_or("--decree required")?)?;
    let reg = vault.register_decree_bytes(&decree).await;
    let mut receipts = vec![];
    for p in flags(args, "--proposal") {
        let raw = std::fs::read(&p)?;
        receipts.push(receipt_json(&vault.verify_and_settle_bytes(&raw).await));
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
    // Wrap the whole probe so a hung RPC cannot block forever.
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
        None => match AlloyChainReader::from_env(&cfg.rpc_url_env) {
            Ok(r) => Arc::new(r),
            Err(e) => {
                tracing::warn!("{e}: every proposal will be rejected ONCHAIN_RPC_UNAVAILABLE (fail closed)");
                Arc::new(UnavailableChain { reason: e })
            }
        },
    };
    let settler: Arc<dyn Settler> = if !cfg.settlement_enabled {
        Arc::new(DisabledSettler { reason: "settlement_enabled = false".into() })
    } else if !chain.is_real() {
        // Defense in depth: AlloySettler::settle also refuses any non-Real attestation (fix B),
        // but serve never even builds a signer when its reader is a mock or unavailable.
        Arc::new(DisabledSettler { reason: "no real RPC (mock/unavailable chain): settlement refused".into() })
    } else {
        match AlloySettler::from_env(
            &cfg.rpc_url_env, &cfg.signer_key_env,
            Duration::from_secs(cfg.receipt_timeout_secs),
            Duration::from_millis(cfg.rpc_timeout_ms),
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
    let ledger = Ledger::open(&cfg.db_path)?;
    let vault = Arc::new(Vault::new(cfg, chain, settler, system_clock(), ledger));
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
