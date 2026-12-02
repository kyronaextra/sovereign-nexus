//! janus-vault entry point.
//!
//!   janus-vault serve                       gRPC server (default)
//!   janus-vault check --decree F --proposal F [...] [--mock-chain F | --rpc-env NAME] [--config F]
//!                                           offline harness used by test-suite/: register one decree,
//!                                           verify proposals, print JSON. ALWAYS verify-only: it can
//!                                           never sign or send (DisabledSettler is hard-wired).
//!   janus-vault probe [--rpc-env NAME] [--config F]
//!                                           read-only, per endpoint (every `rpc_url_envs` entry, or
//!                                           just NAME): chain id, USDC code size, decimals(), tip, and
//!                                           whether all endpoints agree. Prints env NAMES only,
//!                                           never URLs.
//!   janus-vault ledger-report [--db F] [--config F]
//!                                           read-only JSON of every reserved/submitted part (legacy
//!                                           rows without payer / pinned nonce / raw tx flagged), for
//!                                           the operator's stuck-tx procedure (cancel/replace is a
//!                                           documented manual procedure, not a subcommand). Opens
//!                                           the DB read-only; never writes, never touches an RPC.

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use janus_vault::chain::{AlloyChainReader, ChainReader, MockChain, QuorumChainReader, UnavailableChain};
use janus_vault::config::JanusConfig;
use janus_vault::grpc;
use janus_vault::ledger::Ledger;
use janus_vault::lumina;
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

fn load_cfg(args: &[String]) -> Result<JanusConfig, BoxErr> {
    let path = flag(args, "--config").or_else(|| std::env::var("JANUS_CONFIG").ok()).map(PathBuf::from).unwrap_or_else(|| "config/janus.toml".into());
    Ok(JanusConfig::load(Some(&path))?)
}

fn reason_name(v: i32) -> &'static str {
    RejectionReason::try_from(v).map(|r| r.as_str_name()).unwrap_or("UNKNOWN")
}

fn receipt_json(r: &Receipt) -> serde_json::Value {
    let sym = r.symmetry.clone().unwrap_or_default();
    let glyphs = lumina::Trace::from_receipt(r);
    json!({
        // Lumina glyph trace (display only): compact, Kyleigh's arrow form, one star per check, intent glyph.
        "glyph_trace": r.glyph_trace,
        "glyph_trace_long": glyphs.render_long(),
        "glyph_stars": glyphs.stars_line(),
        "glyph_intent": glyphs.intent_symbol(),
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
    // Hermetic ledger: in-memory, so the verify-only harness never touches the server's DB.
    let ledger = Ledger::open_memory().await?;
    let vault = Vault::new(cfg, chain.clone(), settler, system_clock(), ledger);
    let decree = std::fs::read(flag(args, "--decree").ok_or("--decree required")?)?;
    let reg = vault.register_decree_bytes(&decree).await;
    let mut receipts = vec![];
    for p in flags(args, "--proposal") {
        let raw = std::fs::read(&p)?;
        receipts.push(receipt_json(&vault.verify_and_settle_bytes(&raw).await));
    }
    let reg_trace = lumina::Trace::from_registration(&reg).render();
    // The decree's trace: a refused registration ends the story at S; otherwise its last receipt's
    // (a two-part decree ends on its second part).
    let decree_trace = match receipts.last().and_then(|r| r["glyph_trace"].as_str()) {
        Some(t) if reg.accepted => t.to_string(),
        _ => reg_trace.clone(),
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "chain": chain.describe(),
            "seal": lumina::OWNER_SEAL,
            "glyph_trace": decree_trace,
            "register": {"accepted": reg.accepted, "reason": reason_name(reg.reason), "message": reg.message, "glyph_trace": reg_trace},
            "receipts": receipts,
        }))?
    );
    Ok(())
}

async fn probe(args: &[String]) -> Result<(), BoxErr> {
    let cfg = match flag(args, "--config") {
        Some(_) => load_cfg(args)?,
        None => JanusConfig::default(),
    };
    let envs = match flag(args, "--rpc-env") {
        Some(one) => vec![one],
        None => cfg.rpc_url_envs.clone(),
    };
    let specs = cfg.token_specs();
    let mut endpoints = vec![];
    let mut seen: Vec<(u64, String)> = Vec::new(); // (chain id, canonical token fingerprint)
    let mut all_ok = true;
    let mut first_tokens: Option<Vec<serde_json::Value>> = None;
    for env in &envs {
        let res = match AlloyChainReader::from_env(env) {
            Err(e) => Err(e),
            // Per-endpoint timeout so a hung RPC cannot block the probe forever.
            Ok(r) => tokio::time::timeout(Duration::from_secs(10), async {
                let id = r.chain_id().await?;
                // Every allowlisted token on this chain: code present, decimals() as the allowlist says.
                let mut tokens = vec![];
                for s in specs.iter().filter(|s| s.chain_id == id) {
                    let code = r.code_len(s.address).await?;
                    let dec = r.erc20_decimals(s.address).await?;
                    // WETH and other non-3009 tokens: skip DOMAIN_SEPARATOR (the helper refuses them).
                    let domain_ok = if s.eip3009 {
                        let computed = janus_vault::eip3009::Eip712Domain::for_token(s)
                            .map_err(|e| janus_vault::chain::ChainError::CallFailed(e.to_string()))?
                            .separator();
                        let onchain = r.eip712_domain_separator(s.address).await?;
                        onchain.is_none_or(|got| got == computed)
                    } else {
                        true
                    };
                    tokens.push(json!({
                        "symbol": s.symbol,
                        "address": format!("{}", s.address),
                        "code_bytes": code,
                        "decimals": dec,
                        "decimals_expected": s.decimals,
                        "eip3009": s.eip3009,
                        "eip712_name": s.eip712_name,
                        "eip712_version": s.eip712_version,
                        "eip712_domain_matches": domain_ok,
                        "ok": code > 0 && dec == s.decimals && domain_ok,
                    }));
                }
                // Round 3: the confirmation-depth / reorg path needs the tip; probe it too.
                let tip = r.latest_block().await?;
                Ok::<_, janus_vault::chain::ChainError>((id, tokens, tip))
            })
            .await
            .map_err(|_| "probe timed out".to_string())
            .and_then(|r| r.map_err(|e| e.to_string())),
        };
        // Env NAME only; errors are URL-redacted by the chain layer.
        match res {
            Ok((id, tokens, tip)) => {
                let token_ok = !tokens.is_empty() && tokens.iter().all(|t| t["ok"] == true);
                if !token_ok {
                    all_ok = false;
                }
                let fingerprint = serde_json::to_string(&tokens).unwrap_or_default();
                if !seen.iter().any(|x| x == &(id, fingerprint.clone())) {
                    seen.push((id, fingerprint));
                }
                first_tokens.get_or_insert_with(|| tokens.clone());
                endpoints.push(json!({"env": env, "ok": token_ok, "chain_id": id, "tokens": tokens, "latest_block": tip}));
            }
            Err(e) => {
                all_ok = false;
                endpoints.push(json!({"env": env, "ok": false, "error": janus_vault::chain::redact_urls(&e)}));
            }
        }
    }
    let agree = all_ok && seen.len() == 1;
    let first_chain = seen.first().map(|f| f.0);
    // Legacy keys for the default USDC entry, kept so existing scripts that read them still work.
    let usdc = first_tokens.as_ref().and_then(|v| v.iter().find(|t| t["symbol"] == "USDC")).cloned();
    println!(
        "{}",
        json!({
            "usdc": format!("{USDC_ARBITRUM_SEPOLIA}"),
            "chain_id": first_chain,
            "usdc_code_bytes": usdc.as_ref().map(|u| u["code_bytes"].clone()),
            "usdc_decimals": usdc.as_ref().map(|u| u["decimals"].clone()),
            "tokens": first_tokens,
            "endpoints": endpoints,
            "all_agree": agree,
        })
    );
    if !agree {
        return Err("probe: an endpoint failed or endpoints disagree".into());
    }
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
        // Defense in depth: AlloySettler::settle also refuses any non-Real attestation (fix B),
        // and a reader that is not ALL-real (quorum mixing mock/unavailable) is not `Real`, so
        // serve never even builds a signer unless every configured endpoint is a real RPC.
        Arc::new(DisabledSettler { reason: "no real RPC (mock/unavailable chain): settlement refused".into() })
    } else {
        match AlloySettler::from_env(
            &cfg.signer_key_env,
            Duration::from_secs(cfg.receipt_timeout_secs),
            Duration::from_millis(cfg.rpc_timeout_ms),
            cfg.min_gas_wei,
            chain.clone(),
        ) {
            Ok(s) => Arc::new(
                s.with_fee_caps(cfg.max_fee_per_gas_wei, cfg.max_gas_limit)
                    .with_confirmations(cfg.confirmations)
                    .with_poll_interval(Duration::from_millis(cfg.receipt_poll_ms)),
            ),
            Err(e) => {
                tracing::warn!("settlement_enabled but signer unavailable: {e}; running verify-only");
                Arc::new(DisabledSettler { reason: e })
            }
        }
    };
    // TLS material is loaded BEFORE anything else starts: a bad path fails startup (closed).
    let tls = grpc::server_tls(&cfg)?;
    tracing::info!(chains = ?cfg.allowed_chain_ids, chain = %chain.describe(), settler = %settler.describe(), db = %cfg.db_path, tls = tls.is_some(), mtls = !cfg.tls_client_ca_path.trim().is_empty(), "JANUS starting on {}", cfg.listen_addr);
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
    // Round 3: persisted decrees survive a restart (re-validated; expired/invalid ones skipped).
    let (loaded, skipped) = vault.reload_decrees().await?;
    tracing::info!(loaded, skipped, "decrees reloaded from ledger");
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
    grpc::router(vault, tls)?.serve(addr).await?;
    Ok(())
}

fn ledger_report(args: &[String]) -> Result<(), BoxErr> {
    let db = match flag(args, "--db") {
        Some(d) => d,
        None => load_cfg(args)?.db_path,
    };
    let rows = Ledger::report_readonly(&db)?;
    println!("{}", serde_json::to_string_pretty(&json!({ "db": db, "seal": lumina::OWNER_SEAL, "open_parts": rows }))?);
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), BoxErr> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();
    // One rustls provider for every TLS user in the process (RPC client + gRPC server).
    grpc::install_crypto_provider();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") => check(&args).await,
        Some("probe") => probe(&args).await,
        Some("ledger-report") => ledger_report(&args),
        Some("serve") | None => serve(&args).await,
        Some(other) => Err(format!("unknown command {other}").into()),
    }
}
