//! What a rejected server certificate is called, and which certificate of several is served for a name. The certificates
//! (tests/fixtures/verify_tls, EC P-256, throwaway test keys) are issued by the `ca.pem` next to them.
use rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer, ServerName};
use s3lite_config::internal::config::load_x509_key_pair;
use s3lite_ctx::Ctx;
use s3lite_http::internal::http::{roots_client_config, wire_tls_connect_error};
use s3lite_http::pkg::certs::{self, ClientHelloInfo};
use std::sync::Arc;

const AUTHORITY: &[u8] = include_bytes!("../fixtures/verify_tls/ca.pem");
const REFERENCE_AUTHORITY: &[u8] = include_bytes!("../fixtures/reference_tls/ca1.pem");

fn path(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// The error of a client that trusts `authority` and asks the server holding `name` for `host`.
async fn rejected(name: &str, host: &str, authority: &[u8]) -> String {
    let certificates = CertificateDer::pem_file_iter(path(&format!("{name}.crt"))).unwrap().map(Result::unwrap).collect();
    let key = PrivateKeyDer::from_pem_file(path(&format!("{name}.key"))).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ServerConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap();
    // served as it is: the server side does not judge the certificate it presents
    let certified = rustls::sign::CertifiedKey::new(certificates, provider.key_provider.load_private_key(key).unwrap());
    let resolver = Arc::new(rustls::sign::SingleCertAndKey::from(certified));
    let server = Arc::new(builder.with_no_client_auth().with_cert_resolver(resolver));
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(authority) {
        roots.add(certificate.unwrap()).unwrap();
    }
    let (client_end, server_end) = tokio::io::duplex(16 << 10);
    let accepting = tokio::spawn(tokio_rustls::TlsAcceptor::from(server).accept(server_end));
    let name = ServerName::try_from(host.to_string()).unwrap();
    let connecting = tokio_rustls::TlsConnector::from(Arc::new(roots_client_config(roots))).connect(name, client_end);
    let error = connecting.await.map(|_| ()).map_err(wire_tls_connect_error).unwrap_err();
    accepting.abort();
    let text = error.to_string();
    text.strip_prefix("tls: failed to verify certificate: x509: ").unwrap_or_else(|| panic!("{text}")).to_string()
}

async fn of_our_authority(name: &str, host: &str) -> String {
    rejected(&format!("verify_tls/{name}"), host, AUTHORITY).await
}

#[tokio::test]
async fn a_certificate_from_the_future_or_for_another_use_is_named() {
    let early = of_our_authority("future", "node2").await;
    assert!(early.starts_with("certificate has expired or is not yet valid: current time 20"), "{early}");
    assert!(early.ends_with("Z is before 2060-01-01T00:00:00Z"), "{early}");
    assert_eq!(of_our_authority("client_only", "node2").await, "certificate specifies an incompatible key usage");
    let critical = of_our_authority("critical", "node2").await;
    assert!(critical.to_lowercase().replace(' ', "").contains("criticalextension"), "{critical}");
}

#[tokio::test]
async fn a_certificate_that_names_no_host_of_the_wanted_kind_says_what_it_has() {
    let legacy = of_our_authority("legacy_cn", "legacy.example.test").await;
    assert_eq!(legacy, "certificate relies on legacy Common Name field, use SANs instead");
    for (name, host) in [("legacy_cn", "other.example.test"), ("email_only", "mail.example.test"), ("addresses", "node2"), ("odd_address", "node2")] {
        let text = of_our_authority(name, host).await;
        assert_eq!(text, format!("certificate is not valid for any names, but wanted to match {host}"), "{name}");
    }
    let wildcard = of_our_authority("wildcard", "a.b.example.test").await;
    assert_eq!(wildcard, "certificate is valid for *.example.test, not a.b.example.test");
}

#[tokio::test]
async fn an_address_is_matched_against_the_addresses_of_the_certificate() {
    let other = of_our_authority("addresses", "10.9.9.9").await;
    assert_eq!(other, "certificate is valid for 10.1.2.3, 2001:db8::1, not 10.9.9.9");
    let none = rejected("reference_tls/san", "10.0.0.1", REFERENCE_AUTHORITY).await;
    assert_eq!(none, "cannot validate certificate for 10.0.0.1 because it doesn't contain any IP SANs");
}

fn served(manager: &certs::Manager, server_name: &str, local_address: &str) -> Vec<u8> {
    let hello = ClientHelloInfo { server_name: server_name.into(), local_addr: local_address.into() };
    (manager.get_certificate())(&hello).unwrap().certificate[0].as_ref().to_vec()
}

fn der_of(name: &str) -> Vec<u8> {
    CertificateDer::from_pem_file(path(&format!("{name}.crt"))).unwrap().to_vec()
}

#[tokio::test]
async fn the_certificate_that_covers_the_name_or_address_is_served() {
    let pair = |name: &str| (path(&format!("{name}.crt")), path(&format!("{name}.key")));
    let (certificate, key) = pair("reference_tls/valid");
    let manager = certs::new_manager(&Ctx::background(), &certificate, &key, load_x509_key_pair).unwrap();
    for name in ["email_only", "legacy_cn", "addresses", "wildcard"] {
        let (certificate, key) = pair(&format!("verify_tls/{name}"));
        manager.add_certificate(&certificate, &key).unwrap();
    }
    for (server_name, local_address, expected) in [
        ("WWW.example.test.", "", "verify_tls/wildcard"),
        ("", "10.1.2.3", "verify_tls/addresses"),
        ("", "[2001:db8::1]", "verify_tls/addresses"),
        ("", "10.9.9.9", "reference_tls/valid"),
        ("mail.example.test.invalid", "", "reference_tls/valid"),
        ("a.b.example.test", "", "reference_tls/valid"),
        (".example.test", "", "reference_tls/valid"),
    ] {
        assert_eq!(served(&manager, server_name, local_address), der_of(expected), "{server_name}{local_address}");
    }
}

#[tokio::test]
async fn a_certificate_that_cannot_be_parsed_is_never_picked_for_a_name() {
    let (certificate, key) = (path("reference_tls/valid.crt"), path("reference_tls/valid.key"));
    let manager = certs::new_manager(&Ctx::background(), &certificate, &key, |certificate: &str, key: &str| {
        let mut loaded = load_x509_key_pair(certificate, key)?;
        if certificate.ends_with("san.crt") {
            loaded.certificate = vec![CertificateDer::from(b"not a certificate".to_vec())];
        }
        Ok(loaded)
    })
    .unwrap();
    manager.add_certificate(&path("reference_tls/san.crt"), &path("reference_tls/san.key")).unwrap();
    assert_eq!(served(&manager, "other.example", ""), der_of("reference_tls/valid"));
}
