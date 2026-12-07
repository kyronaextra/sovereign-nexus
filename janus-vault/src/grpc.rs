//! gRPC surface. Requests arrive already wire-checked by `parser::StrictCodec`; handlers re-encode
//! (byte-identical, because canonical) and run the full parser + symmetry pipeline.

use prost::Message;
use std::sync::Arc;
use tonic::{Request, Response, Status};

use crate::config::JanusConfig;
use crate::pb::janus_server::{Janus, JanusServer};
use crate::pb::{Receipt, RegisterDecreeResponse, SettlementProposal, W4RomanDecree};
use crate::vault::Vault;

pub struct JanusService {
    pub vault: Arc<Vault>,
}

#[tonic::async_trait]
impl Janus for JanusService {
    async fn register_decree(&self, req: Request<W4RomanDecree>) -> Result<Response<RegisterDecreeResponse>, Status> {
        let raw = req.into_inner().encode_to_vec();
        Ok(Response::new(self.vault.register_decree_bytes(&raw).await))
    }

    async fn verify_and_settle(&self, req: Request<SettlementProposal>) -> Result<Response<Receipt>, Status> {
        let raw = req.into_inner().encode_to_vec();
        // Round 3: run on a DETACHED task. When a client deadline expires or the caller hangs up,
        // tonic drops this handler future; without the spawn that would cancel verify/settle
        // mid-flight (e.g. after broadcast but before the ledger records the hash), leaving a
        // reserved part with an untracked tx. The spawned task always runs to completion.
        let vault = self.vault.clone();
        tokio::spawn(async move { vault.verify_and_settle_bytes(&raw).await })
            .await
            .map(Response::new)
            .map_err(|e| Status::internal(format!("verify task failed: {e}")))
    }
}

/// Pin the process-wide rustls provider to ring. Two backends are compiled in (see Cargo.toml),
/// and without an explicit choice rustls panics at the first TLS handshake (found by the round-3
/// mTLS test). Idempotent: a second call (or a provider installed earlier) is a no-op.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// TLS for the gRPC listener (round 3), built from the config's PEM paths. `Ok(None)` = plaintext
/// (config validation already refused plaintext on a non-loopback address unless the operator
/// opted in). With `tls_client_ca_path` set, clients MUST present a certificate signed by that CA
/// (mutual TLS); a client without one cannot complete the handshake.
pub fn server_tls(cfg: &JanusConfig) -> Result<Option<tonic::transport::ServerTlsConfig>, String> {
    install_crypto_provider();
    if !cfg.tls_enabled() {
        return Ok(None);
    }
    let (cert, key) = (cfg.tls_cert_path.trim(), cfg.tls_key_path.trim());
    let read = |p: &str, what: &str| std::fs::read(p).map_err(|e| format!("cannot read TLS {what} ({e})"));
    let mut tls = tonic::transport::ServerTlsConfig::new().identity(tonic::transport::Identity::from_pem(read(cert, "certificate")?, read(key, "key")?));
    let ca = cfg.tls_client_ca_path.trim();
    if !ca.is_empty() {
        tls = tls.client_ca_root(tonic::transport::Certificate::from_pem(read(ca, "client CA")?)).client_auth_optional(false);
    }
    Ok(Some(tls))
}

/// The JANUS gRPC router with the JANUS service, optionally behind TLS / mTLS.
pub fn router(vault: Arc<Vault>, tls: Option<tonic::transport::ServerTlsConfig>) -> Result<tonic::transport::server::Router, tonic::transport::Error> {
    let mut b = tonic::transport::Server::builder();
    if let Some(t) = tls {
        b = b.tls_config(t)?;
    }
    Ok(b.add_service(JanusServer::new(JanusService { vault })))
}
