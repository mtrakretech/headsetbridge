//! QUIC/TLS 1.3 configs that authenticate peers by pinned certificate fingerprint.

use crate::identity::{DeviceIdentity, Fingerprint};
use quinn::crypto::rustls::{QuicClientConfig, QuicServerConfig};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, SignatureScheme};
use std::sync::Arc;
use std::time::Duration;

pub const ALPN: &[u8] = b"hb/1";

/// Decides whether a client certificate fingerprint may complete the handshake.
pub type ClientPolicy = Arc<dyn Fn(&Fingerprint) -> bool + Send + Sync>;

pub fn fingerprint_of(cert_der: &[u8]) -> Fingerprint {
    Fingerprint::of(cert_der)
}

/// Fingerprint of the peer's end-entity certificate on an established connection.
pub fn peer_fingerprint(conn: &quinn::Connection) -> Option<Fingerprint> {
    let id = conn.peer_identity()?;
    let certs = id.downcast_ref::<Vec<CertificateDer<'static>>>()?;
    certs.first().map(|c| fingerprint_of(c))
}

/// ring provider: pure Rust + asm, cross-compiles for Android with only the NDK (aws-lc-rs
/// would need CMake). It lacks post-quantum key exchange, hence the deprecation notice.
#[allow(deprecated)]
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn transport() -> Arc<quinn::TransportConfig> {
    let mut t = quinn::TransportConfig::default();
    t.keep_alive_interval(Some(Duration::from_secs(2)));
    // Phone and PC share a LAN: start from a LAN-like round trip instead of QUIC's 333 ms
    // guess, so a lost packet early in a connection is noticed and re-sent sooner.
    t.initial_rtt(Duration::from_millis(20));
    // 20 s: phones in Wi-Fi power save can go quiet for several seconds; 8 s dropped them at random.
    t.max_idle_timeout(Some(quinn::IdleTimeout::try_from(Duration::from_secs(20)).unwrap()));
    t.datagram_receive_buffer_size(Some(256 * 1024));
    t.datagram_send_buffer_size(256 * 1024);
    Arc::new(t)
}

#[derive(Debug)]
struct PinnedServer {
    pin: Option<Fingerprint>,
    algs: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedServer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.pin {
            Some(pin) if fingerprint_of(end_entity) != pin => {
                Err(rustls::Error::General("server fingerprint does not match pairing".into()))
            }
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.algs)
    }

    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

struct PolicyClient {
    policy: ClientPolicy,
    algs: WebPkiSupportedAlgorithms,
}

impl std::fmt::Debug for PolicyClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PolicyClient")
    }
}

impl ClientCertVerifier for PolicyClient {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(&self, end_entity: &CertificateDer<'_>, _i: &[CertificateDer<'_>], _now: UnixTime) -> Result<ClientCertVerified, rustls::Error> {
        if (self.policy)(&fingerprint_of(end_entity)) {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(rustls::Error::General("device is not paired".into()))
        }
    }

    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.algs)
    }

    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// PC side: listens, requires a client certificate accepted by `policy`.
pub fn server_config(id: &DeviceIdentity, policy: ClientPolicy) -> quinn::ServerConfig {
    let p = provider();
    let verifier = Arc::new(PolicyClient { policy, algs: p.signature_verification_algorithms });
    let mut tls = rustls::ServerConfig::builder_with_provider(p)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("tls13 supported")
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![id.rustls_cert()], id.rustls_key())
        .expect("valid identity");
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut cfg = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls).expect("quic tls")));
    cfg.transport_config(transport());
    cfg
}

/// Phone side: connects; `server_fp = None` trusts on first use (read it back with
/// [`peer_fingerprint`]), `Some` pins the PC.
pub fn client_config(id: &DeviceIdentity, server_fp: Option<Fingerprint>) -> quinn::ClientConfig {
    let p = provider();
    let verifier = Arc::new(PinnedServer { pin: server_fp, algs: p.signature_verification_algorithms });
    let mut tls = rustls::ClientConfig::builder_with_provider(p)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("tls13 supported")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(vec![id.rustls_cert()], id.rustls_key())
        .expect("valid identity");
    tls.alpn_protocols = vec![ALPN.to_vec()];
    let mut cfg = quinn::ClientConfig::new(Arc::new(QuicClientConfig::try_from(tls).expect("quic tls")));
    cfg.transport_config(transport());
    cfg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{DeviceIdentity, Fingerprint};
    use std::net::SocketAddr;
    use std::time::Duration;

    async fn spawn_server(id: &DeviceIdentity, policy: ClientPolicy) -> SocketAddr {
        let ep = quinn::Endpoint::server(server_config(id, policy), "127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = ep.local_addr().unwrap();
        tokio::spawn(async move {
            while let Some(inc) = ep.accept().await {
                tokio::spawn(async move {
                    if let Ok(conn) = inc.await {
                        while let Ok((mut s, mut r)) = conn.accept_bi().await {
                            let mut b = [0u8; 4];
                            if r.read_exact(&mut b).await.is_ok() {
                                let _ = s.write_all(&b).await;
                                let _ = s.finish();
                            }
                        }
                    }
                });
            }
        });
        addr
    }

    /// True if the client completed a handshake and an echo round-trip.
    async fn echo(client: &DeviceIdentity, pin: Option<Fingerprint>, addr: SocketAddr) -> bool {
        let mut ep = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        ep.set_default_client_config(client_config(client, pin));
        let fut = async {
            let conn = ep.connect(addr, "hb.local").ok()?.await.ok()?;
            let (mut s, mut r) = conn.open_bi().await.ok()?;
            s.write_all(b"ping").await.ok()?;
            s.finish().ok()?;
            let mut b = [0u8; 4];
            r.read_exact(&mut b).await.ok()?;
            Some(&b == b"ping")
        };
        tokio::time::timeout(Duration::from_secs(5), fut).await.ok().flatten().unwrap_or(false)
    }

    #[tokio::test]
    async fn pinned_client_accepts_matching_server() {
        let server = DeviceIdentity::generate("pc").unwrap();
        let phone = DeviceIdentity::generate("phone").unwrap();
        let addr = spawn_server(&server, std::sync::Arc::new(|_: &Fingerprint| true)).await;
        assert!(echo(&phone, Some(server.fingerprint()), addr).await);
        assert!(echo(&phone, None, addr).await, "trust-on-first-use accepts any server");
    }

    #[tokio::test]
    async fn pinned_client_rejects_other_server() {
        let server = DeviceIdentity::generate("pc").unwrap();
        let other = DeviceIdentity::generate("other").unwrap();
        let phone = DeviceIdentity::generate("phone").unwrap();
        let addr = spawn_server(&server, std::sync::Arc::new(|_: &Fingerprint| true)).await;
        assert!(!echo(&phone, Some(other.fingerprint()), addr).await);
    }

    #[tokio::test]
    async fn unknown_client_rejected() {
        let server = DeviceIdentity::generate("pc").unwrap();
        let trusted = DeviceIdentity::generate("trusted").unwrap();
        let stranger = DeviceIdentity::generate("stranger").unwrap();
        let ok_fp = trusted.fingerprint();
        let addr = spawn_server(&server, std::sync::Arc::new(move |fp: &Fingerprint| *fp == ok_fp)).await;
        assert!(!echo(&stranger, Some(server.fingerprint()), addr).await);
        assert!(echo(&trusted, Some(server.fingerprint()), addr).await, "server keeps serving trusted clients");
    }

    #[test]
    fn peer_fingerprint_matches_identity() {
        let id = DeviceIdentity::generate("x").unwrap();
        assert_eq!(fingerprint_of(id.cert_der()), id.fingerprint());
    }
}
