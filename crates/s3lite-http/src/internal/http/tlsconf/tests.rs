use super::*;
use rustls::client::ResolvesClientCert;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject as _};

const CERT: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.crt"));
const KEY: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/valid.key"));
const CA: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/reference_tls/ca1.pem"));

fn certificate() -> Arc<TlsCert> {
    Arc::new(TlsCert::from_pem(CERT, KEY).unwrap())
}

fn roots() -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from_pem_slice(CA).unwrap()).unwrap();
    roots
}

#[test]
fn the_client_certificate_resolver_has_a_short_debug_form() {
    let resolver = ClientCertResolver {
        get: Arc::new(|| Err(anyhow::anyhow!("none"))),
        provider: Arc::new(aws_lc_rs::default_provider()),
        keys: CertKeyCache::default(),
    };
    assert_eq!(format!("{resolver:?}"), "clientCertResolver");
}

#[test]
fn tls12_cipher_selection_keeps_tls13_suites_available() {
    let suite = u16::from(rustls::CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256);
    let limited = provider(&[suite]);
    let tls12: Vec<_> = limited
        .cipher_suites
        .iter()
        .filter_map(|cipher| match cipher {
            SupportedCipherSuite::Tls12(_) => Some(u16::from(cipher.suite())),
            SupportedCipherSuite::Tls13(_) => None,
        })
        .collect();
    assert_eq!(tls12, [suite]);
    assert!(limited.cipher_suites.iter().any(|cipher| matches!(cipher, SupportedCipherSuite::Tls13(_))));
    assert!(provider(&[]).cipher_suites.len() > limited.cipher_suites.len());
    assert_eq!(protocol_versions(TlsVersion::Tls13), [&rustls::version::TLS13]);
}

#[test]
fn certificate_cache_reuses_a_key_and_evicts_old_reloads() {
    let cache = CertKeyCache::default();
    let provider = provider(&[]);
    let leaf = certificate();
    let first = cache.get(&provider, &leaf).unwrap();
    assert!(Arc::ptr_eq(&first, &cache.get(&provider, &leaf).unwrap()));
    for _ in 0..8 {
        let replacement = certificate();
        let loaded = cache.get(&provider, &replacement).unwrap();
        assert_eq!(loaded.cert, replacement.certificate);
    }
    assert!(!Arc::ptr_eq(&first, &cache.get(&provider, &leaf).unwrap()));
}

#[test]
fn certificate_cache_rejects_missing_or_unreadable_private_keys() {
    let cache = CertKeyCache::default();
    let crypto = provider(&[]);
    let without_key = Arc::new(TlsCert { certificate: certificate().certificate.clone(), private_key: None });
    let error = cache.get(&crypto, &without_key).err().unwrap();
    assert_eq!(error.to_string(), "tls: certificate has no private key");
    let unreadable = Arc::new(TlsCert {
        certificate: without_key.certificate.clone(),
        private_key: Some(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(vec![0, 1, 2]))),
    });
    let error = cache.get(&crypto, &unreadable).err().unwrap();
    assert!(error.to_string().contains("failed to parse private key"));
}

#[test]
fn client_certificate_callback_errors_and_unusable_keys_produce_no_certificate() {
    let refused = ClientCertResolver {
        get: Arc::new(|| Err(anyhow!("key not loaded"))),
        provider: provider(&[]),
        keys: CertKeyCache::default(),
    };
    assert!(refused.has_certs());
    assert!(refused.resolve(&[], &[]).is_none());
    let public_only = ClientCertResolver {
        get: Arc::new(|| Ok(Arc::new(TlsCert { certificate: certificate().certificate.clone(), private_key: None }))),
        ..refused
    };
    assert!(public_only.resolve(&[], &[]).is_none());
}

#[test]
fn tls_server_requires_a_certificate_and_suitable_roots_for_verified_clients() {
    let error = ServerTls::new(&ServerTlsConfig::default()).err().unwrap();
    assert!(error.to_string().contains("neither certificate nor get_certificate"));
    let mut config = ServerTlsConfig {
        certificate: Some(certificate()),
        client_auth: ClientAuth::RequireAndVerify,
        ..Default::default()
    };
    let error = ServerTls::new(&config).err().unwrap();
    assert!(error.to_string().starts_with("tls:"));
    assert!(error.to_string().contains("trust anchors"));
    config.client_cas = Some(roots());
    let tls = ServerTls::new(&config).unwrap();
    assert!(Arc::ptr_eq(&tls.base, &tls.config_for(&ClientHelloInfo::default()).unwrap()));
    let client = roots_client_config(rustls::RootCertStore::empty());
    assert!(client.alpn_protocols.is_empty());
}

#[test]
fn dynamic_certificate_selection_preserves_the_callback_error() {
    let tls = ServerTls::new(&ServerTlsConfig {
        get_certificate: Some(Arc::new(|hello| {
            assert_eq!(hello.server_name, "missing.example");
            assert_eq!(hello.local_addr, "192.0.2.4");
            Err(anyhow!("no certificate selected"))
        })),
        ..Default::default()
    })
    .unwrap();
    let error = tls
        .config_for(&ClientHelloInfo { server_name: "missing.example".into(), local_addr: "192.0.2.4".into() })
        .err()
        .unwrap();
    assert_eq!(error.to_string(), "no certificate selected");
}

#[test]
fn certificate_configuration_fails_when_the_selected_key_pair_has_no_key() {
    let public = Arc::new(TlsCert { certificate: certificate().certificate.clone(), private_key: None });
    let static_config = ServerTlsConfig { certificate: Some(public.clone()), ..Default::default() };
    assert_eq!(ServerTls::new(&static_config).err().unwrap().to_string(), "tls: certificate has no private key");
    let dynamic_config = ServerTlsConfig {
        get_certificate: Some(Arc::new(move |_| Ok(public.clone()))),
        ..Default::default()
    };
    let tls = ServerTls::new(&dynamic_config).unwrap();
    let error = tls.config_for(&ClientHelloInfo::default()).err().unwrap();
    assert_eq!(error.to_string(), "tls: certificate has no private key");
}

async fn negotiate(server: ServerTls, client: rustls::ClientConfig) -> Result<TlsConnInfo> {
    let (remote, local) = tokio::io::duplex(16_384);
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client));
    let server_name = ServerName::try_from("node1").unwrap();
    let (client, server) = tokio::join!(connector.connect(server_name, remote), async move {
        let hello = super::super::accept_tls(Box::new(local)).await?;
        let name = hello.client_hello().server_name().unwrap_or_default().to_string();
        let info = ClientHelloInfo { server_name: name.clone(), local_addr: "192.0.2.4".into() };
        let stream = hello.into_stream(server.config_for(&info)?).await?;
        Ok::<_, anyhow::Error>(connection_state(stream.get_ref().1, &name))
    });
    let result = server?;
    client?;
    Ok(result)
}

#[tokio::test]
async fn verify_if_given_allows_a_client_without_a_certificate() {
    let tls = ServerTls::new(&ServerTlsConfig {
        certificate: Some(certificate()),
        client_auth: ClientAuth::VerifyIfGiven,
        client_cas: Some(roots()),
        ..Default::default()
    })
    .unwrap();
    let client = new_client_config(&TlsConfig { root_c_as: Some(roots()), ..Default::default() }, false).unwrap();
    let state = negotiate(tls, client).await.unwrap();
    assert!(state.handshake_complete && state.peer_certificates.is_empty());
}

#[tokio::test]
async fn tls13_handshake_resolves_the_selected_server_and_client_certificates() {
    let host = certificate();
    let server = ServerTls::new(&ServerTlsConfig {
        get_certificate: Some(Arc::new(move |hello| {
            assert_eq!(hello.server_name, "node1");
            assert_eq!(hello.local_addr, "192.0.2.4");
            Ok(host.clone())
        })),
        client_auth: ClientAuth::RequireAny,
        min_version: TlsVersion::Tls13,
        alpn_protocols: vec!["h2".into()],
        ..Default::default()
    })
    .unwrap();
    let client = new_client_config(
        &TlsConfig {
            insecure_skip_verify: true,
            client_session_cache: 4,
            get_client_certificate: Some(Arc::new(|| Ok(certificate()))),
            ..Default::default()
        },
        true,
    )
    .unwrap();
    let state = negotiate(server, client).await.unwrap();
    assert_eq!(state.version, u16::from(rustls::ProtocolVersion::TLSv1_3));
    assert_eq!((state.negotiated_protocol.as_str(), state.server_name.as_str()), ("h2", "node1"));
    assert!(state.handshake_complete);
    assert_eq!(state.peer_certificates, certificate().certificate);
}

#[tokio::test]
async fn tls12_handshakes_check_signatures_with_and_without_trust_roots() {
    for skip in [false, true] {
        let server = ServerTls::new(&ServerTlsConfig {
            certificate: Some(certificate()),
            client_auth: ClientAuth::Request,
            ..Default::default()
        })
        .unwrap();
        let provider = provider(&[]);
        let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS12])
            .unwrap();
        let client = client_config(
            &TlsConfig {
                insecure_skip_verify: skip,
                root_c_as: Some(roots()),
                get_client_certificate: Some(Arc::new(|| Ok(certificate()))),
                ..Default::default()
            },
            false,
            provider,
            builder,
        );
        let state = negotiate(server, client).await.unwrap();
        assert_eq!(state.version, u16::from(rustls::ProtocolVersion::TLSv1_2));
        assert_eq!(state.peer_certificates, certificate().certificate);
        assert!(state.negotiated_protocol.is_empty());
    }
}
