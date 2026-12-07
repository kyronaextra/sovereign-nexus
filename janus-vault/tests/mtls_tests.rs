//! Round 3 item 5: mutual-TLS round trip on the real JANUS gRPC router. A throwaway CA and
//! server/client certificates are generated at run time with rcgen (nothing is committed).
//! A client presenting a CA-signed cert gets a real answer; a client without a cert, or with a
//! cert from another CA, cannot complete the handshake; a plaintext client is refused.
mod common;
use common::*;

use std::sync::Arc;
use tonic::transport::{Certificate, Channel, ClientTlsConfig, Identity};

use janus_vault::config::JanusConfig;
use janus_vault::pb::{RegisterDecreeResponse, W4RomanDecree};

struct Pki {
    ca_pem: String,
    server: (String, String),
    client: (String, String),
}

fn ca() -> (rcgen::Certificate, rcgen::KeyPair) {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut p = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
    p.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    p.distinguished_name.push(rcgen::DnType::CommonName, "test ca");
    (p.self_signed(&key).unwrap(), key)
}

fn leaf(name: &str, ca: &rcgen::Certificate, ca_key: &rcgen::KeyPair) -> (String, String) {
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = rcgen::CertificateParams::new(vec![name.to_string()]).unwrap().signed_by(&key, ca, ca_key).unwrap();
    (cert.pem(), key.serialize_pem())
}

fn pki() -> Pki {
    let (c, k) = ca();
    Pki { ca_pem: c.pem(), server: leaf("localhost", &c, &k), client: leaf("hermes", &c, &k) }
}

/// Start JANUS with TLS (+ client CA) on an ephemeral loopback port; returns the https URL.
async fn start(p: &Pki) -> (String, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "janus-mtls-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let w = |n: &str, s: &str| {
        let f = dir.join(n);
        std::fs::write(&f, s).unwrap();
        f.to_string_lossy().into_owned()
    };
    let (cert, key, ca) = (w("server.pem", &p.server.0), w("server.key", &p.server.1), w("ca.pem", &p.ca_pem));
    let toml = format!(
        "listen_addr = \"0.0.0.0:50052\"\ntls_cert_path = \"{cert}\"\ntls_key_path = \"{key}\"\ntls_client_ca_path = \"{ca}\"\nrequire_two_part = false\n"
    );
    // A non-loopback listen address is accepted because TLS is configured (no opt-in needed).
    let c = JanusConfig::from_toml_str(&toml).unwrap();
    let tls = janus_vault::grpc::server_tls(&c).unwrap().expect("tls configured");
    let vault = Arc::new(vault_with(Arc::new(honest_chain()), settler(confirmed()), c));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let router = janus_vault::grpc::router(vault, Some(tls)).unwrap();
    tokio::spawn(router.serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(l)));
    (format!("https://localhost:{port}"), dir)
}

async fn register(ch: Channel) -> Result<RegisterDecreeResponse, String> {
    let mut g = tonic::client::Grpc::new(ch);
    g.ready().await.map_err(|e| e.to_string())?;
    let path = tonic::codegen::http::uri::PathAndQuery::from_static("/nexus.v1.Janus/RegisterDecree");
    let codec = tonic::codec::ProstCodec::<W4RomanDecree, RegisterDecreeResponse>::default();
    g.unary(tonic::Request::new(decree()), path, codec).await.map(|r| r.into_inner()).map_err(|e| e.to_string())
}

async fn connect(url: &str, tls: Option<ClientTlsConfig>) -> Result<Channel, String> {
    let mut ep = Channel::from_shared(url.to_string()).unwrap().connect_timeout(std::time::Duration::from_secs(3));
    if let Some(t) = tls {
        ep = ep.tls_config(t).map_err(|e| e.to_string())?;
    }
    ep.connect().await.map_err(|e| format!("{e:?}"))
}

#[tokio::test]
async fn mtls_round_trip_and_refusals() {
    let p = pki();
    let (url, dir) = start(&p).await;
    let base = || ClientTlsConfig::new().ca_certificate(Certificate::from_pem(&p.ca_pem)).domain_name("localhost");

    // 1. CA-signed client cert: full round trip, real JANUS answer.
    let ch = connect(&url, Some(base().identity(Identity::from_pem(&p.client.0, &p.client.1)))).await.expect("mTLS connect");
    let resp = register(ch).await.expect("mTLS call");
    assert!(resp.accepted, "{}", resp.message);

    // 2. TLS but NO client cert: refused (handshake or first call fails).
    let r = match connect(&url, Some(base())).await {
        Ok(ch) => register(ch).await.map(|_| ()),
        Err(e) => Err(e),
    };
    assert!(r.is_err(), "a client without a certificate must be refused");

    // 3. Client cert from ANOTHER CA: refused.
    let (oc, ok) = ca();
    let (oc_pem, ok_pem) = leaf("hermes", &oc, &ok);
    let r = match connect(&url, Some(base().identity(Identity::from_pem(oc_pem, ok_pem)))).await {
        Ok(ch) => register(ch).await.map(|_| ()),
        Err(e) => Err(e),
    };
    assert!(r.is_err(), "a client cert from an unknown CA must be refused");

    // 4. Plaintext h2 to the TLS port: refused.
    let plain = url.replace("https://", "http://");
    let r = match connect(&plain, None).await {
        Ok(ch) => register(ch).await.map(|_| ()),
        Err(e) => Err(e),
    };
    assert!(r.is_err(), "plaintext must be refused on a TLS listener");

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn tls_config_errors_fail_closed() {
    // cert without key, CA without cert: refused by config validation.
    assert!(JanusConfig::from_toml_str("tls_cert_path = \"/x.pem\"").is_err());
    assert!(JanusConfig::from_toml_str("tls_client_ca_path = \"/x.pem\"").is_err());
    // Paths set but unreadable: server_tls errors (startup fails), never silently plaintext.
    let c = JanusConfig::from_toml_str("tls_cert_path = \"/nonexistent/c.pem\"\ntls_key_path = \"/nonexistent/k.pem\"").unwrap();
    assert!(janus_vault::grpc::server_tls(&c).is_err());
    // Nothing configured: plaintext (loopback default).
    assert!(janus_vault::grpc::server_tls(&JanusConfig::default()).unwrap().is_none());
}
