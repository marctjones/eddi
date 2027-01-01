//! TLS 1.3 peer authentication for onion meeting streams.
//!
//! The onion circuit proves the host holds the onion identity key. That is a
//! route check. The application identity check is TLS 1.3 with the raw
//! Ed25519 `PeerId` keys.

use crate::error::{Error, Result};
use crate::PeerId;
use rcgen::{CertificateParams, KeyPair, PKCS_ED25519};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme,
};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::{TlsAcceptor, TlsConnector};

const TLS_SERVER_NAME: &str = "eddi-p2p.invalid";

#[derive(Debug)]
struct PeerCertVerifier {
    expected: Option<PeerId>,
    provider: Arc<CryptoProvider>,
}

impl PeerCertVerifier {
    fn peer_from_cert(cert: &CertificateDer<'_>) -> Result<PeerId> {
        let key = ed25519_public_from_cert(cert.as_ref()).ok_or(Error::IdentityMismatch)?;
        Ok(PeerId::from_bytes(key))
    }

    fn check_expected(&self, cert: &CertificateDer<'_>) -> std::result::Result<(), rustls::Error> {
        let peer = Self::peer_from_cert(cert).map_err(|_| {
            rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding)
        })?;
        if let Some(expected) = self.expected {
            if peer != expected {
                return Err(rustls::Error::InvalidCertificate(
                    rustls::CertificateError::UnknownIssuer,
                ));
            }
        }
        Ok(())
    }
}

impl ServerCertVerifier for PeerCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        self.check_expected(end_entity)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl ClientCertVerifier for PeerCertVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::UnknownIssuer,
            ));
        }
        self.check_expected(end_entity)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub(crate) struct OnionTls {
    server: Arc<ServerConfig>,
    client: Arc<ClientConfig>,
}

impl OnionTls {
    pub(crate) fn new(secret: [u8; 32], expected: Option<PeerId>) -> Result<Self> {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let (certs, key) = identity_cert(secret)?;
        let verifier = Arc::new(PeerCertVerifier {
            expected,
            provider: Arc::clone(&provider),
        });
        let server = ServerConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|err| Error::Connection(err.to_string()))?
            .with_client_cert_verifier(verifier.clone())
            .with_single_cert(certs.clone(), key.clone_key())
            .map_err(|err| Error::Connection(err.to_string()))?;
        let client = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|err| Error::Connection(err.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_client_auth_cert(certs, key)
            .map_err(|err| Error::Connection(err.to_string()))?;
        Ok(Self {
            server: Arc::new(server),
            client: Arc::new(client),
        })
    }

    pub(crate) async fn accept<S>(&self, stream: S) -> Result<(tokio_rustls::server::TlsStream<S>, PeerId)>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let tls = TlsAcceptor::from(Arc::clone(&self.server))
            .accept(stream)
            .await
            .map_err(|err| Error::Connection(err.to_string()))?;
        let peer = peer_from_tls(tls.get_ref().1.peer_certificates())?;
        Ok((tls, peer))
    }

    pub(crate) async fn connect<S>(
        &self,
        stream: S,
        expected: PeerId,
    ) -> Result<tokio_rustls::client::TlsStream<S>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let name = ServerName::try_from(TLS_SERVER_NAME)
            .map_err(|err| Error::Connection(err.to_string()))?
            .to_owned();
        let tls = TlsConnector::from(Arc::clone(&self.client))
            .connect(name, stream)
            .await
            .map_err(|err| Error::Connection(err.to_string()))?;
        let peer = peer_from_tls(tls.get_ref().1.peer_certificates())?;
        if peer != expected {
            return Err(Error::IdentityMismatch);
        }
        Ok(tls)
    }
}

fn identity_cert(secret: [u8; 32]) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>)> {
    let pkcs8 = ed25519_pkcs8(&secret);
    let key_pair = KeyPair::from_pkcs8_der_and_sign_algo(
        &PrivatePkcs8KeyDer::from(pkcs8.clone()),
        &PKCS_ED25519,
    )
    .map_err(|err| Error::Storage(err.to_string()))?;
    let mut params = CertificateParams::new(vec![TLS_SERVER_NAME.to_string()])
        .map_err(|err| Error::Storage(err.to_string()))?;
    params.distinguished_name = rcgen::DistinguishedName::new();
    let cert = params
        .self_signed(&key_pair)
        .map_err(|err| Error::Storage(err.to_string()))?;
    Ok((
        vec![CertificateDer::from(cert.der().to_vec())],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8)),
    ))
}

fn ed25519_pkcs8(secret: &[u8; 32]) -> Vec<u8> {
    let mut der = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    der.extend_from_slice(secret);
    der
}

fn peer_from_tls(certs: Option<&[CertificateDer<'_>]>) -> Result<PeerId> {
    let cert = certs
        .and_then(|list| list.first())
        .ok_or(Error::IdentityMismatch)?;
    let key = ed25519_public_from_cert(cert.as_ref()).ok_or(Error::IdentityMismatch)?;
    Ok(PeerId::from_bytes(key))
}

fn ed25519_public_from_cert(cert: &[u8]) -> Option<[u8; 32]> {
    // SubjectPublicKeyInfo for Ed25519 ends with the 32-byte public key.
    const PREFIX: &[u8] = &[
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
    ];
    cert.windows(PREFIX.len() + 32)
        .find(|window| window.starts_with(PREFIX))
        .and_then(|window| window[PREFIX.len()..].try_into().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkcs8_wraps_the_identity_seed() {
        let der = ed25519_pkcs8(&[7u8; 32]);
        assert_eq!(der.len(), 48);
        assert_eq!(&der[16..], &[7u8; 32]);
    }
}
