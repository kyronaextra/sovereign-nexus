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
    /// gRPC listen address. Plaintext is only allowed on loopback unless `allow_insecure_listen`
    /// is set or TLS is configured (round 3).
    pub listen_addr: String,
    /// Explicit opt-in for plaintext gRPC on a non-loopback address (e.g. a private container
    /// network). Also settable with JANUS_ALLOW_INSECURE_LISTEN=true.
    pub allow_insecure_listen: bool,
    /// Server certificate chain + key (PEM file PATHS, never inline). Both or neither.
    pub tls_cert_path: String,
    pub tls_key_path: String,
    /// CA (PEM path) that client certificates must chain to. When set, clients MUST present a
    /// certificate (mTLS). Requires the server cert/key.
    pub tls_client_ca_path: String,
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
    /// Minimum ETH (wei) the payer must hold for gas, checked on chain (verify and pre-sign).
    pub min_gas_wei: u64,
    /// Per-RPC-call timeout for the on-chain check. Timeout = fail closed.
    pub rpc_timeout_ms: u64,
    /// Master switch. When false JANUS verifies but never broadcasts; status stays `not_sent`.
    pub settlement_enabled: bool,
    /// Names of the env vars holding the RPC URLs. Reads need `quorum` of them to agree.
    pub rpc_url_envs: Vec<String>,
    /// How many of `rpc_url_envs` must return the same answer for every read. 1..=len.
    pub quorum: usize,
    /// Name of the env var holding the signer private key (hex). The value is never logged.
    pub signer_key_env: String,
    /// Seconds to wait for a receipt before reporting `submitted`.
    pub receipt_timeout_secs: u64,
    /// How often the settler polls for the receipt while waiting (milliseconds).
    pub receipt_poll_ms: u64,
    /// Blocks on top of a receipt (counting its own) before a part counts as CONFIRMED or
    /// REVERTED. Until then it stays SUBMITTED, and part 2 cannot verify.
    pub confirmations: u64,
    /// CONFIRMED parts whose block is within this many blocks of the tip are re-checked by the
    /// reconciler; if the receipt quorum no longer agrees, the part goes back to SUBMITTED.
    pub reorg_window_blocks: u64,
    /// A SUBMITTED part with no receipt is re-broadcast (same signed bytes, never re-signed) at
    /// most once per this many seconds.
    pub rebroadcast_interval_secs: u64,
    /// Hard cap on `maxFeePerGas` (wei). A node quoting more than this makes JANUS refuse to sign.
    pub max_fee_per_gas_wei: u64,
    /// Hard cap on the tx gas limit. Arbitrum gas limits include the L1 data component, so this is
    /// higher than on L1; an estimate above it makes JANUS refuse to sign.
    pub max_gas_limit: u64,
    /// Part 1 of a two-part payment, in basis points of the total (IMPER splits; JANUS re-checks).
    pub first_part_bps: u64,
    /// When true, a payment large enough to split (>= 2 units) MUST arrive as two parts, so a
    /// dishonest IMPER cannot skip the small first part by sending `total_parts = 1`. True by
    /// default; the verify-only `check` harness overrides it from its own config file.
    pub require_two_part: bool,
    /// SQLite file holding the ledger (nonces, decrees, spend, parts). Persisted.
    pub db_path: String,
    /// How often the reconciler sweeps `submitted` parts (seconds).
    pub reconcile_interval_secs: u64,
    /// A `submitted` part past its deadline + this grace, with no on-chain tx, is released.
    pub reconcile_grace_secs: i64,
    /// `used_nonce` rows past their deadline are pruned at most once per this interval.
    pub prune_interval_secs: u64,
}

impl Default for JanusConfig {
    fn default() -> Self {
        Self {
            listen_addr: "127.0.0.1:50052".into(),
            allow_insecure_listen: false,
            tls_cert_path: String::new(),
            tls_key_path: String::new(),
            tls_client_ca_path: String::new(),
            allowed_chain_ids: vec![ARBITRUM_SEPOLIA_CHAIN_ID],
            allow_mainnet: false,
            merchant_deny_list: vec![],
            merchant_contract_allowlist: vec![],
            max_per_tx_units: 1_000_000,     // 1 USDC
            max_daily_units: 5_000_000,      // 5 USDC
            min_gas_wei: 10_000_000_000_000, // 0.00001 ETH
            rpc_timeout_ms: 5_000,
            settlement_enabled: false,
            rpc_url_envs: vec!["ARB_SEPOLIA_RPC_URL".into()],
            quorum: 1,
            signer_key_env: "JANUS_SIGNER_PRIVATE_KEY".into(),
            receipt_timeout_secs: 60,
            receipt_poll_ms: 2_000,
            confirmations: 3,
            reorg_window_blocks: 64,
            rebroadcast_interval_secs: 60,
            max_fee_per_gas_wei: 2_000_000_000, // 2 gwei
            max_gas_limit: 3_000_000,
            first_part_bps: 1000,
            require_two_part: true,
            db_path: "janus-ledger.sqlite".into(),
            reconcile_interval_secs: 30,
            reconcile_grace_secs: 300,
            prune_interval_secs: 300,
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
        if let Ok(v) = std::env::var("JANUS_ALLOW_INSECURE_LISTEN") {
            c.allow_insecure_listen = v.eq_ignore_ascii_case("true") || v == "1";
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

    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.allowed_chain_ids.is_empty() {
            return Err(ConfigError::Invalid("allowed_chain_ids is empty".into()));
        }
        for id in &self.allowed_chain_ids {
            match *id {
                ARBITRUM_SEPOLIA_CHAIN_ID => {}
                ARBITRUM_ONE_CHAIN_ID if self.allow_mainnet => {}
                ARBITRUM_ONE_CHAIN_ID => return Err(ConfigError::Invalid("Arbitrum One (42161) requires allow_mainnet = true".into())),
                other => return Err(ConfigError::Invalid(format!("chain {other} is not Arbitrum; only Arbitrum is supported"))),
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
        if self.rpc_url_envs.is_empty() {
            return Err(ConfigError::Invalid("rpc_url_envs must not be empty".into()));
        }
        if self.quorum == 0 || self.quorum > self.rpc_url_envs.len() {
            return Err(ConfigError::Invalid(format!("quorum {} must be 1..={}", self.quorum, self.rpc_url_envs.len())));
        }
        if self.max_fee_per_gas_wei == 0 || self.max_gas_limit < 21_000 {
            return Err(ConfigError::Invalid("max_fee_per_gas_wei must be > 0 and max_gas_limit >= 21000".into()));
        }
        if 2 * self.quorum <= self.rpc_url_envs.len() {
            return Err(ConfigError::Invalid(format!("quorum {} of {} endpoints must be a strict majority", self.quorum, self.rpc_url_envs.len())));
        }
        if self.reconcile_interval_secs == 0 {
            return Err(ConfigError::Invalid("reconcile_interval_secs must be > 0".into()));
        }
        if self.prune_interval_secs == 0 {
            return Err(ConfigError::Invalid("prune_interval_secs must be > 0".into()));
        }
        if self.confirmations == 0 || self.receipt_poll_ms == 0 || self.rebroadcast_interval_secs == 0 {
            return Err(ConfigError::Invalid("confirmations, receipt_poll_ms and rebroadcast_interval_secs must be > 0".into()));
        }
        if self.reorg_window_blocks < self.confirmations {
            return Err(ConfigError::Invalid("reorg_window_blocks must be >= confirmations".into()));
        }
        let (cert, key, ca) = (!self.tls_cert_path.trim().is_empty(), !self.tls_key_path.trim().is_empty(), !self.tls_client_ca_path.trim().is_empty());
        if cert != key {
            return Err(ConfigError::Invalid("tls_cert_path and tls_key_path must be set together".into()));
        }
        if ca && !cert {
            return Err(ConfigError::Invalid("tls_client_ca_path needs tls_cert_path + tls_key_path".into()));
        }
        if !cert && !self.allow_insecure_listen && !is_loopback(&self.listen_addr) {
            return Err(ConfigError::Invalid(format!(
                "plaintext gRPC on non-loopback {} needs TLS (tls_cert_path/tls_key_path) or allow_insecure_listen = true",
                self.listen_addr
            )));
        }
        Ok(())
    }

    /// True when the server should terminate TLS.
    pub fn tls_enabled(&self) -> bool {
        !self.tls_cert_path.trim().is_empty()
    }
}

/// `127.0.0.0/8`, `::1` or `localhost[:port]`. Anything unparsable is NOT loopback (fail closed).
pub fn is_loopback(addr: &str) -> bool {
    if let Ok(sa) = addr.parse::<std::net::SocketAddr>() {
        return sa.ip().is_loopback();
    }
    if let Ok(ip) = addr.parse::<std::net::IpAddr>() {
        return ip.is_loopback();
    }
    let host = addr.rsplit_once(':').map(|(h, _)| h).unwrap_or(addr);
    host.eq_ignore_ascii_case("localhost")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plaintext_listen_needs_loopback_tls_or_opt_in() {
        assert!(JanusConfig::default().validate().is_ok(), "default listens on loopback");
        assert!(JanusConfig::from_toml_str("listen_addr = \"0.0.0.0:50052\"").is_err());
        assert!(JanusConfig::from_toml_str("listen_addr = \"0.0.0.0:50052\"\nallow_insecure_listen = true").is_ok());
        assert!(JanusConfig::from_toml_str("listen_addr = \"0.0.0.0:50052\"\ntls_cert_path = \"/c.pem\"\ntls_key_path = \"/k.pem\"").is_ok());
        assert!(JanusConfig::from_toml_str("listen_addr = \"[::1]:1\"").is_ok());
        assert!(JanusConfig::from_toml_str("listen_addr = \"localhost:1\"").is_ok());
        assert!(JanusConfig::from_toml_str("listen_addr = \"janus.internal:1\"").is_err());
        // cert without key, CA without server cert
        assert!(JanusConfig::from_toml_str("tls_cert_path = \"/c.pem\"").is_err());
        assert!(JanusConfig::from_toml_str("tls_client_ca_path = \"/ca.pem\"").is_err());
    }

    #[test]
    fn depth_settings_validated() {
        assert!(JanusConfig::from_toml_str("confirmations = 0").is_err());
        assert!(JanusConfig::from_toml_str("confirmations = 10\nreorg_window_blocks = 5").is_err());
        assert_eq!(JanusConfig::default().confirmations, 3);
    }

    #[test]
    fn require_two_part_defaults_true() {
        assert!(JanusConfig::default().require_two_part);
        // the harness config disables it explicitly
        let c = JanusConfig::from_toml_str(include_str!("../tests/fixtures/janus-check.toml")).unwrap();
        assert!(!c.require_two_part);
    }

    #[test]
    fn quorum_validation() {
        assert!(JanusConfig::from_toml_str("quorum = 0").is_err());
        assert!(JanusConfig::from_toml_str("quorum = 2").is_err(), "default rpc_url_envs has 1 entry");
        assert!(JanusConfig::from_toml_str("rpc_url_envs = [\"A\",\"B\"]\nquorum = 2").is_ok());
        assert!(JanusConfig::from_toml_str("rpc_url_envs = []").is_err());
        assert!(JanusConfig::from_toml_str("rpc_url_envs = [\"A\",\"B\"]\nquorum = 1").is_err(), "1 of 2 is not a majority");
        assert!(JanusConfig::from_toml_str("rpc_url_envs = [\"A\",\"B\",\"C\"]\nquorum = 2").is_ok());
    }
}
