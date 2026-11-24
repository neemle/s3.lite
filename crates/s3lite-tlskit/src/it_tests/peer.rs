//! `summarize` and `verify_client_chain`.
use crate::it_tests::der;
use crate::{summarize, verify_client_chain, CertSummary};

fn assert_summary_names(test_summarize: &CertSummary) {
    assert_eq!(test_summarize.subject_cn, "tester");
    assert_eq!(test_summarize.subject_orgs, vec!["Acme".to_string()]);
    assert_eq!(test_summarize.issuer_cn, "tlskit-inter");
    assert!(!test_summarize.is_ca && test_summarize.client_auth_usage);
    assert_eq!(test_summarize.dns_names, vec!["client.example".to_string()]);
    assert_eq!(test_summarize.email_addresses, vec!["tester@example.com".to_string()]);
    assert_eq!(test_summarize.uris, vec!["spiffe://example/tester".to_string()]);
}

fn assert_summary_algorithms_and_raw(test_summarize: &CertSummary) {
    assert_eq!(test_summarize.public_key_algorithm, "1.2.840.10045.2.1");
    assert_eq!(test_summarize.signature_algorithm, "1.2.840.10045.4.3.2");
    assert!(test_summarize.not_before < test_summarize.not_after);
    assert!(!test_summarize.issuer_raw.is_empty() && !test_summarize.subject_raw.is_empty() && test_summarize.issuer_raw != test_summarize.subject_raw);
}

#[test]
fn a_client_certificate_is_summarized() {
    let test_summarize = summarize(&der("client.pem")).unwrap();
    assert_summary_names(&test_summarize);
    assert_summary_algorithms_and_raw(&test_summarize);
}

#[test]
fn ca_flag_and_key_usage_are_read() {
    assert!(summarize(&der("root.pem")).unwrap().is_ca);
    assert!(summarize(&der("inter.pem")).unwrap().is_ca);
    assert!(!summarize(&der("serveronly.pem")).unwrap().client_auth_usage);
    assert!(summarize(&der("valid.crt")).unwrap().client_auth_usage, "server and client authentication");
    assert!(summarize(&der("anyeku.pem")).unwrap().client_auth_usage, "any extended key usage");
    assert!(!summarize(&der("root.pem")).unwrap().client_auth_usage, "no extended key usage extension");
}

#[test]
fn bad_input_is_rejected() {
    assert!(summarize(&[1, 2, 3]).is_err());
    let mut trailing = der("client.pem");
    trailing.push(0);
    let error = summarize(&trailing).err().unwrap().to_string();
    assert!(error.contains("trailing"), "{error}");
}

#[test]
fn a_chain_through_an_intermediate_verifies() {
    let roots = vec![der("root.pem")];
    verify_client_chain(&roots, &der("client.pem"), &[der("inter.pem")]).unwrap();
    verify_client_chain(&[der("ca1.pem")], &der("valid.crt"), &[]).unwrap();
}

#[test]
fn a_chain_without_its_intermediate_or_root_is_rejected() {
    assert!(verify_client_chain(&[der("root.pem")], &der("client.pem"), &[]).is_err(), "missing intermediate");
    assert!(verify_client_chain(&[der("ca1.pem")], &der("client.pem"), &[der("inter.pem")]).is_err(), "other root");
    assert!(verify_client_chain(&[der("ca1.pem")], &der("ca2leaf.crt"), &[]).is_err(), "unknown authority");
    assert!(verify_client_chain(&[], &der("client.pem"), &[der("inter.pem")]).is_err(), "no roots at all");
}

#[test]
fn expired_and_wrong_usage_certificates_are_rejected() {
    assert!(verify_client_chain(&[der("ca1.pem")], &der("expired.crt"), &[]).is_err());
    let server_only = der("serveronly.pem");
    let error = verify_client_chain(&[server_only.clone()], &server_only, &[]).err().unwrap().to_string();
    assert!(error.starts_with("x509: "), "{error}");
}
