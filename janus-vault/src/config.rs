use alloy::primitives::Address;
use serde::Deserialize;
use std::path::Path;
use std::str::FromStr;

use crate::symmetry::{USDC_ARBITRUM_ONE, USDC_ARBITRUM_SEPOLIA, USDC_DECIMALS};
use crate::{ARBITRUM_ONE_CHAIN_ID, ARBITRUM_SEPOLIA_CHAIN_ID};

/// One approved token, as written in `[[allowed_tokens]]` in the TOML config.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedToken {
    /// Chain the token lives on (421614 Arbitrum Sepolia, or 42161 only with `allow_mainnet`).
    pub chain_id: u64,
    /// Token contract address (0x + 40 hex).
    pub address: String,
    /// Display name used in logs and the probe output. Never used to pick a token on the wire.
    pub symbol: String,
    /// Decimals the contract must report on chain. JANUS checks `decimals()` against this value.
    pub decimals: u8,
}

/// An [`AllowedToken`] with its address parsed. This is what the verification code uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenSpec {
    pub chain_id: u64,
    pub address: Address,
    pub symbol: String,
    pub decimals: u8,
}

impl AllowedToken {
    fn parse(&self) -> Result<TokenSpec, ConfigError> {
        let address = Address::from_str(self.address.trim()).map_err(|_| ConfigError::Invalid(format!("allowed_tokens: bad address {:?}", self.address)))?;
        Ok(TokenSpec { chain_id: self.chain_id, address, symbol: self.symbol.trim().to_string(), decimals: self.decimals })
    }
}

/// The built-in default allowlist: Circle's USDC on Arbitrum Sepolia and on Arbitrum One. The
/// Arbitrum One entry is inert unless `allow_mainnet` is on and 42161 is in `allowed_chain_ids`.
pub fn default_allowed_tokens() -> Vec<AllowedToken> {
    vec![
        AllowedToken { chain_id: ARBITRUM_SEPOLIA_CHAIN_ID, address: USDC_ARBITRUM_SEPOLIA.to_string(), symbol: "USDC".into(), decimals: USDC_DECIMALS },
        AllowedToken { chain_id: ARBITRUM_ONE_CHAIN_ID, address: USDC_ARBITRUM_ONE.to_string(), symbol: "USDC".into(), decimals: USDC_DECIMALS },
    ]
}

/// JANUS configuration. Loaded from TOML (see `config/janus.toml`), then env overrides.
/// Secrets are never stored here: only the *names* of the env vars that hold them.
/// Which tokens JANUS will pay is the `allowed_tokens` allowlist. It defaults to Circle's USDC only;
/// any other token (for example the x402JANA test token) appears only if the operator adds it to
/// the config. A token that is not on the list is rejected with `TOKEN_NOT_ALLOWLISTED`.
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
    /// Approved tokens (`[[allowed_tokens]]` in TOML). If you set this key it REPLACES the default
    /// (Circle USDC on Arbitrum Sepolia and One), so list USDC again to keep it. A decree or proposal
    /// whose (chain id, token address) is not in this list is rejected, and the on-chain check
    /// requires the contract to have code and `decimals()` equal to the entry's `decimals`.
    pub allowed_tokens: Vec<AllowedToken>,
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
            allowed_tokens: default_allowed_tokens(),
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

    /// The allowlisted token for this (chain id, address), if any.
    pub fn allowed_token(&self, chain_id: u64, token: Address) -> Option<TokenSpec> {
        self.allowed_tokens.iter().filter_map(|t| t.parse().ok()).find(|t| t.chain_id == chain_id && t.address == token)
    }

    /// Every allowlisted token (addresses parsed). `validate` guarantees they all parse.
    pub fn token_specs(&self) -> Vec<TokenSpec> {
        self.allowed_tokens.iter().filter_map(|t| t.parse().ok()).collect()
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
        self.validate_tokens()?;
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

    /// Allowlist rules. Everything here fails closed (a bad entry stops JANUS from starting).
    fn validate_tokens(&self) -> Result<(), ConfigError> {
        let bad = |m: String| Err(ConfigError::Invalid(format!("allowed_tokens: {m}")));
        if self.allowed_tokens.is_empty() {
            return bad("must not be empty (an empty allowlist would refuse every payment)".into());
        }
        let mut seen: Vec<TokenSpec> = Vec::new();
        for entry in &self.allowed_tokens {
            let spec = entry.parse()?;
            // Circle's own Arbitrum One USDC is part of the default list and is inert while mainnet is
            // off (the chain gate rejects 42161 first). Any OTHER mainnet token needs allow_mainnet.
            let default_mainnet_usdc = spec.chain_id == ARBITRUM_ONE_CHAIN_ID && spec.address == USDC_ARBITRUM_ONE;
            match spec.chain_id {
                ARBITRUM_SEPOLIA_CHAIN_ID => {}
                ARBITRUM_ONE_CHAIN_ID if self.allow_mainnet || default_mainnet_usdc => {}
                ARBITRUM_ONE_CHAIN_ID => return bad(format!("{} on Arbitrum One (42161) requires allow_mainnet = true", spec.symbol)),
                other => return bad(format!("{} is on chain {other}; only Arbitrum is supported", spec.symbol)),
            }
            if spec.address == Address::ZERO {
                return bad(format!("{} has the zero address", spec.symbol));
            }
            let sym_ok =
                !spec.symbol.is_empty() && spec.symbol.len() <= 32 && spec.symbol.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
            if !sym_ok {
                return bad(format!("bad symbol {:?} (1-32 chars of A-Z a-z 0-9 . _ -)", spec.symbol));
            }
            // JANUS spend limits (`max_per_tx_units`, `max_daily_units`) are written in 6-decimal base
            // units and are shared by every token, so a token with other decimals would silently
            // get the wrong limit. Refuse it until per-token limits exist.
            if spec.decimals != USDC_DECIMALS {
                return bad(format!(
                    "{} has decimals = {}; only {USDC_DECIMALS}-decimal tokens are supported (spend limits are in {USDC_DECIMALS}-decimal units)",
                    spec.symbol, spec.decimals
                ));
            }
            // The symbol USDC is reserved for Circle's contract: nobody can list a look-alike as "USDC",
            // and Circle's contract cannot be listed under another name.
            let circle = [(ARBITRUM_SEPOLIA_CHAIN_ID, USDC_ARBITRUM_SEPOLIA), (ARBITRUM_ONE_CHAIN_ID, USDC_ARBITRUM_ONE)];
            let is_circle = circle.contains(&(spec.chain_id, spec.address));
            let says_usdc = spec.symbol.eq_ignore_ascii_case("USDC");
            if says_usdc != is_circle {
                return bad(format!("symbol USDC is reserved for Circle's USDC contract ({} at {})", spec.symbol, spec.address));
            }
            if seen.iter().any(|s| s.chain_id == spec.chain_id && s.address == spec.address) {
                return bad(format!("{} at {} is listed twice for chain {}", spec.symbol, spec.address, spec.chain_id));
            }
            if seen.iter().any(|s| s.chain_id == spec.chain_id && s.symbol.eq_ignore_ascii_case(&spec.symbol)) {
                return bad(format!("symbol {} is used by two tokens on chain {}", spec.symbol, spec.chain_id));
            }
            seen.push(spec);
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

    fn tok(chain: u64, addr: &str, sym: &str, dec: u8) -> String {
        format!("[[allowed_tokens]]\nchain_id = {chain}\naddress = \"{addr}\"\nsymbol = \"{sym}\"\ndecimals = {dec}\n")
    }
    const CIRCLE: &str = "0x75faf114eafb1BDbe2F0316DF893fd58CE46AA4d";
    const X402: &str = "0x4D9b4ea6B9B2E629617dd3309FA90aaC6368c6Bc";

    #[test]
    fn allowed_tokens_default_is_usdc_only_and_valid() {
        let c = JanusConfig::default();
        assert!(c.validate().is_ok());
        assert!(c.token_specs().iter().all(|t| t.symbol == "USDC"));
        assert_eq!(c.token_specs().len(), 2);
    }

    #[test]
    fn allowed_tokens_accepts_x402jana_alongside_usdc() {
        let t = format!("{}{}", tok(421_614, CIRCLE, "USDC", 6), tok(421_614, X402, "x402JANA", 6));
        let c = JanusConfig::from_toml_str(&t).unwrap();
        let x = c.allowed_token(421_614, Address::from_str(X402).unwrap()).unwrap();
        assert_eq!((x.symbol.as_str(), x.decimals), ("x402JANA", 6));
        // lowercase and checksummed spellings of one address are the same token
        let lower = format!("{}{}", tok(421_614, CIRCLE, "USDC", 6), tok(421_614, &X402.to_lowercase(), "x402JANA", 6));
        assert!(JanusConfig::from_toml_str(&lower).is_ok());
    }

    #[test]
    fn allowed_tokens_rejects_bad_entries() {
        let usdc = tok(421_614, CIRCLE, "USDC", 6);
        let bad: Vec<(&str, String)> = vec![
            ("empty list", "allowed_tokens = []".to_string()),
            ("bad address", format!("{usdc}{}", tok(421_614, "0x1234", "BAD", 6))),
            ("zero address", format!("{usdc}{}", tok(421_614, "0x0000000000000000000000000000000000000000", "ZERO", 6))),
            ("non-6 decimals", format!("{usdc}{}", tok(421_614, X402, "x402JANA", 18))),
            ("unsupported chain", format!("{usdc}{}", tok(1, X402, "x402JANA", 6))),
            ("mainnet token without allow_mainnet", format!("{usdc}{}", tok(42_161, X402, "x402JANA", 6))),
            ("look-alike called USDC", format!("{usdc}{}", tok(421_614, X402, "USDC", 6))),
            ("lowercase usdc look-alike", format!("{usdc}{}", tok(421_614, X402, "usdc", 6))),
            ("Circle USDC under another name", tok(421_614, CIRCLE, "CASH", 6)),
            ("duplicate address", format!("{usdc}{}{}", tok(421_614, X402, "A", 6), tok(421_614, X402, "B", 6))),
            ("duplicate symbol", format!("{usdc}{}{}", tok(421_614, X402, "A", 6), tok(421_614, "0x5555555555555555555555555555555555555555", "a", 6))),
            ("empty symbol", format!("{usdc}{}", tok(421_614, X402, "", 6))),
            ("symbol with spaces", format!("{usdc}{}", tok(421_614, X402, "x402 JANA", 6))),
            ("unknown key", format!("{usdc}extra = 1\n")),
        ];
        for (name, toml) in bad {
            assert!(JanusConfig::from_toml_str(&toml).is_err(), "{name} must be refused");
        }
    }

    #[test]
    fn allowed_tokens_mainnet_token_needs_allow_mainnet() {
        let mainnet =
            format!("allow_mainnet = true\nallowed_chain_ids = [421614, 42161]\n{}{}", tok(421_614, CIRCLE, "USDC", 6), tok(42_161, X402, "x402JANA", 6));
        assert!(JanusConfig::from_toml_str(&mainnet).is_ok());
    }
}
