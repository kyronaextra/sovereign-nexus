use alloy::primitives::Address;
use serde::Deserialize;
use std::path::Path;
use std::str::FromStr;

use crate::{ARBITRUM_ONE_CHAIN_ID, ARBITRUM_SEPOLIA_CHAIN_ID};

/// JANUS configuration. Loaded from TOML (see `config/janus.toml`), then env overrides.
/// Secrets are never stored here: only the *names* of the env vars that hold them.
/// The USDC contract is NOT configurable: it is pinned in `symmetry::canonical_usdc`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JanusConfig {
    pub listen_addr: String,
    /// Chain ids JANUS will sign for. Default: Arbitrum Sepolia only.
    pub allowed_chain_ids: Vec<u64>,
    /// Must be explicitly true before Arbitrum One (mainnet) may appear in `allowed_chain_ids`.
    pub allow_mainnet: bool,
    /// Merchant addresses JANUS refuses to pay.
    pub merchant_deny_list: Vec<String>,
    /// Contract merchants that are allowed anyway (default: none; merchants must be EOAs).
    pub merchant_contract_allowlist: Vec<String>,
    /// Per-transaction cap in USDC base units (6 decimals).
    pub max_per_tx_units: u64,
    /// Rolling UTC-day cap in USDC base units.
    pub max_daily_units: u64,
    /// Minimum ETH (wei) the payer must hold for gas, checked on chain.
    pub min_gas_wei: u64,
    /// Cap on the per-gas max fee JANUS will accept (wei). The live `eth_gasPrice` * 2 is clamped to
    /// this, so a lying RPC cannot inflate the fee.
    pub max_fee_per_gas_wei: u64,
    /// Cap on the gas limit JANUS will sign (estimate * 1.2, clamped).
    pub max_gas_limit: u64,
    /// Per-RPC-call timeout for the on-chain check. Timeout = fail closed.
    pub rpc_timeout_ms: u64,
    /// Master switch. When false JANUS verifies but never broadcasts; status stays `not_sent`.
    pub settlement_enabled: bool,
    /// Env var NAMES holding RPC URLs. Every read must be agreed by a strict majority (quorum).
    pub rpc_url_envs: Vec<String>,
    /// How many of `rpc_url_envs` must agree on every value. Strict majority of the list length.
    pub quorum: usize,
    /// Name of the env var holding the signer private key (hex). The value is never logged.
    pub signer_key_env: String,
    /// Seconds to wait for a receipt before reporting `submitted`.
    pub receipt_timeout_secs: u64,
    /// Poll interval while waiting for a receipt.
    pub receipt_poll_ms: u64,
    /// Part 1 of a two-part payment, in basis points of the total (IMPER splits; JANUS re-checks).
    pub first_part_bps: u64,
    /// When true, a payment large enough to split (>= 2 units) MUST arrive as two parts.
    pub require_two_part: bool,
    /// SQLite file holding the ledger (nonces, per-decree spend, daily spend, parts).
    pub db_path: String,
    /// Blocks that must sit on top of a receipt before a part counts as CONFIRMED (fix 1).
    pub confirmations: u64,
    /// How often the reconciler re-broadcasts a stuck SUBMITTED tx (same bytes) and re-checks
    /// CONFIRMED parts still inside the reorg window.
    pub reconcile_interval_secs: u64,
    /// Extra seconds past a part's deadline before a NotFound part may be released.
    pub reconcile_grace_secs: u64,
    /// How often expired nonces are pruned.
    pub prune_interval_secs: u64,
    /// Refuse a non-loopback plaintext listen address unless this is true (fix 8).
    pub allow_insecure_listen: bool,
    /// Server cert/key (PEM) enabling mTLS on the gRPC listener. Both empty = plaintext.
    pub tls_cert_path: String,
    pub tls_key_path: String,
    /// Client CA (PEM). When set, the client certificate is required (mTLS).
    pub tls_client_ca_path: String,
}

impl Default for JanusConfig {
    fn default() -> Self {
        Self {
            listen_addr: "0.0.0.0:50052".into(),
            allowed_chain_ids: vec![ARBITRUM_SEPOLIA_CHAIN_ID],
            allow_mainnet: false,
            merchant_deny_list: vec![],
            merchant_contract_allowlist: vec![],
            max_per_tx_units: 1_000_000, // 1 USDC
            max_daily_units: 5_000_000,  // 5 USDC
            min_gas_wei: 10_000_000_000_000, // 0.00001 ETH
            max_fee_per_gas_wei: 2_000_000_000, // 2 gwei
            max_gas_limit: 3_000_000,
            rpc_timeout_ms: 5_000,
            settlement_enabled: false,
            rpc_url_envs: vec!["ARB_SEPOLIA_RPC_URL".into()],
            quorum: 1,
            signer_key_env: "JANUS_SIGNER_PRIVATE_KEY".into(),
            receipt_timeout_secs: 60,
            receipt_poll_ms: 2_000,
            first_part_bps: 1000,
            require_two_part: true,
            db_path: "janus-ledger.sqlite".into(),
            confirmations: 3,
            reconcile_interval_secs: 30,
            reconcile_grace_secs: 300,
            prune_interval_secs: 300,
            allow_insecure_listen: false,
            tls_cert_path: String::new(),
            tls_key_path: String::new(),
            tls_client_ca_path: String::new(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("invalid config: {0}")]
    Invalid(String),
}

impl JanusConfig {
    pub fn from_toml_str(s: &str) -> Result<Self, ConfigError> {
        let c: JanusConfig = toml::from_str(s)?;
        c.validate()?;
        Ok(c)
    }

    pub fn load(path: Option<&Path>) -> Result<Self, ConfigError> {
        let mut c = match path {
            Some(p) if p.exists() => toml::from_str(&std::fs::read_to_string(p)?)?,
            _ => JanusConfig::default(),
        };
        if let Ok(v) = std::env::var("JANUS_LISTEN_ADDR") {
            if !v.is_empty() {
                c.listen_addr = v;
            }
        }
        if let Ok(v) = std::env::var("JANUS_SETTLEMENT_ENABLED") {
            c.settlement_enabled = v.eq_ignore_ascii_case("true") || v == "1";
        }
        if let Ok(v) = std::env::var("JANUS_DB_PATH") {
            if !v.is_empty() {
                c.db_path = v;
            }
        }
        c.validate()?;
        Ok(c)
    }

    pub fn deny_list(&self) -> Vec<Address> {
        self.merchant_deny_list.iter().filter_map(|a| Address::from_str(a.trim()).ok()).collect()
    }

    pub fn contract_allowlist(&self) -> Vec<Address> {
        self.merchant_contract_allowlist.iter().filter_map(|a| Address::from_str(a.trim()).ok()).collect()
    }

    /// True when the listener serves plaintext (no server cert configured).
    pub fn is_plaintext(&self) -> bool {
        self.tls_cert_path.trim().is_empty() && self.tls_key_path.trim().is_empty()
    }

    /// True when the listen address is a loopback host (127.0.0.1 / ::1 / localhost).
    pub fn is_loopback_listen(&self) -> bool {
        let host = self.listen_addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(&self.listen_addr);
        let host = host.trim_matches(['[', ']']);
        matches!(host, "127.0.0.1" | "::1" | "localhost")
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.allowed_chain_ids.is_empty() {
            return Err(ConfigError::Invalid("allowed_chain_ids is empty".into()));
        }
        for id in &self.allowed_chain_ids {
            match *id {
                ARBITRUM_SEPOLIA_CHAIN_ID => {}
                ARBITRUM_ONE_CHAIN_ID if self.allow_mainnet => {}
                ARBITRUM_ONE_CHAIN_ID => {
                    return Err(ConfigError::Invalid("Arbitrum One (42161) requires allow_mainnet = true".into()))
                }
                other => {
                    return Err(ConfigError::Invalid(format!("chain {other} is not Arbitrum; only Arbitrum is supported")))
                }
            }
        }
        for a in self.merchant_deny_list.iter().chain(self.merchant_contract_allowlist.iter()) {
            if Address::from_str(a.trim()).is_err() {
                return Err(ConfigError::Invalid(format!("bad address in config: {a}")));
            }
        }
        if self.max_per_tx_units == 0 || self.max_daily_units < self.max_per_tx_units {
            return Err(ConfigError::Invalid("need 0 < max_per_tx_units <= max_daily_units".into()));
        }
        if self.rpc_timeout_ms == 0 {
            return Err(ConfigError::Invalid("rpc_timeout_ms must be > 0".into()));
        }
        if self.first_part_bps == 0 || self.first_part_bps >= 10_000 {
            return Err(ConfigError::Invalid("first_part_bps must be between 1 and 9999".into()));
        }
        if self.db_path.trim().is_empty() {
            return Err(ConfigError::Invalid("db_path must not be empty".into()));
        }
        if self.confirmations < 1 {
            return Err(ConfigError::Invalid("confirmations must be >= 1".into()));
        }
        if self.max_fee_per_gas_wei == 0 || self.max_gas_limit == 0 {
            return Err(ConfigError::Invalid("max_fee_per_gas_wei and max_gas_limit must be > 0".into()));
        }
        if self.receipt_poll_ms == 0 {
            return Err(ConfigError::Invalid("receipt_poll_ms must be > 0".into()));
        }
        if self.rpc_url_envs.is_empty() {
            return Err(ConfigError::Invalid("rpc_url_envs must not be empty".into()));
        }
        if self.quorum == 0 || 2 * self.quorum <= self.rpc_url_envs.len() {
            return Err(ConfigError::Invalid(format!(
                "quorum {} is not a strict majority of {} rpc_url_envs",
                self.quorum,
                self.rpc_url_envs.len()
            )));
        }
        // fix 8: plaintext on a non-loopback address must be opted into.
        if self.is_plaintext() && !self.is_loopback_listen() && !self.allow_insecure_listen {
            return Err(ConfigError::Invalid(
                "plaintext listen on a non-loopback address needs allow_insecure_listen = true".into(),
            ));
        }
        // TLS must be complete: both cert and key, or neither.
        if self.tls_cert_path.trim().is_empty() != self.tls_key_path.trim().is_empty() {
            return Err(ConfigError::Invalid("tls_cert_path and tls_key_path must be set together".into()));
        }
        if !self.tls_client_ca_path.trim().is_empty() && self.is_plaintext() {
            return Err(ConfigError::Invalid("tls_client_ca_path is set but no server cert/key".into()));
        }
        Ok(())
    }
}
