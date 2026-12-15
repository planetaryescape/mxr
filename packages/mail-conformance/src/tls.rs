//! Ephemeral self-signed loopback TLS certificates and rustls server acceptors.

use rcgen::{CertificateParams, DnType, KeyPair, SanType};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::ServerConfig;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use tokio_rustls::TlsAcceptor;

/// Self-signed loopback TLS identity for IMAP/SMTP implicit TLS and STARTTLS.
#[derive(Clone)]
pub struct LoopbackTls {
    pub acceptor: TlsAcceptor,
    pub cert_pem: String,
    pub cert_sha256: String,
}

impl LoopbackTls {
    /// Generate a fresh self-signed certificate valid for `127.0.0.1` and `localhost`.
    pub fn generate() -> Result<Self, String> {
        let mut params = CertificateParams::default();
        params.distinguished_name.push(
            DnType::CommonName,
            rcgen::DnValue::Utf8String("localhost".to_string()),
        );
        params.subject_alt_names = vec![
            SanType::DnsName(
                "localhost"
                    .try_into()
                    .map_err(|e| format!("invalid DNS SAN: {e}"))?,
            ),
            SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        ];

        let key_pair =
            KeyPair::generate().map_err(|e| format!("keypair generation failed: {e}"))?;
        let cert = params
            .self_signed(&key_pair)
            .map_err(|e| format!("self-signed cert generation failed: {e}"))?;

        let cert_der = cert.der().to_vec();
        let cert_pem = cert.pem();
        let digest = Sha256::digest(&cert_der);
        let cert_sha256 = digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();

        let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key_pair.serialize_der()));
        #[expect(
            deprecated,
            reason = "ring avoids cmake/aws-lc-sys build requirements for loopback test certs"
        )]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let server_cfg = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| format!("rustls protocol versions failed: {e}"))?
            .with_no_client_auth()
            .with_single_cert(vec![CertificateDer::from(cert_der)], key_der)
            .map_err(|e| format!("rustls server config failed: {e}"))?;

        Ok(Self {
            acceptor: TlsAcceptor::from(Arc::new(server_cfg)),
            cert_pem,
            cert_sha256,
        })
    }
}
