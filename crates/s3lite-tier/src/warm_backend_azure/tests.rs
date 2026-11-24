//! The Azure warm backend: which tier configurations build a store, the access tier of the storage class, and the calls over a
//! store (the in-memory one).
use super::*;
use std::sync::Arc;
use crate::cmd::{AzureConf, CloudTier, WarmBackendAzure, access_tier, new_warm_backend_azure};
use std::collections::HashMap;
use s3lite_types::cmd::InvalidRange;
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_admin_types as admin_types;
use object_store::memory::InMemory;
use tokio::io::AsyncReadExt;

fn config() -> admin_types::TierAzure {
    admin_types::TierAzure {
        name: "BLOB".to_string(),
        account_name: "account".to_string(),
        account_key: "a2V5LWJ5dGVz".to_string(),
        bucket: "container".to_string(),
        prefix: "tier/".to_string(),
        storage_class: "cool".to_string(),
        ..Default::default()
    }
}

fn principal() -> admin_types::ServicePrincipalAuth {
    admin_types::ServicePrincipalAuth { tenant_id: "tenant".to_string(), client_id: "client".to_string(), client_secret: "secret".to_string() }
}

fn refusal_of(conf: admin_types::TierAzure) -> String {
    AzureConf { tier_azure: conf }.ensure_valid().unwrap_err().to_string()
}

#[test]
fn the_storage_class_is_an_access_tier_when_it_names_one() {
    assert_eq!(access_tier("hot"), "Hot");
    assert_eq!(access_tier("COLD"), "Cold");
    assert_eq!(access_tier("P30"), "P30");
    assert_eq!(access_tier("premium"), "Premium");
    assert_eq!(access_tier(""), "");
    assert_eq!(access_tier("STANDARD_IA"), "", "a class of another cloud is no access tier");
}

#[test]
fn any_part_of_a_principal_next_to_a_key_is_a_second_way_to_sign_in_and_any_missing_part_is_none() {
    for part in 0..3 {
        let mut alone = admin_types::ServicePrincipalAuth::default();
        match part {
            0 => alone.tenant_id = "tenant".to_string(),
            1 => alone.client_id = "client".to_string(),
            _ => alone.client_secret = "secret".to_string(),
        }
        assert!(refusal_of(admin_types::TierAzure { sp_auth: alone, ..config() }).contains("multiple authentication"), "part {part} next to a key");
        let mut missing = principal();
        match part {
            0 => missing.tenant_id.clear(),
            1 => missing.client_id.clear(),
            _ => missing.client_secret.clear(),
        }
        assert!(refusal_of(admin_types::TierAzure { account_key: String::new(), sp_auth: missing, ..config() }).contains("no authentication"), "part {part} missing");
    }
}

#[test]
fn a_key_that_is_not_base64_builds_no_store() {
    let conf = admin_types::TierAzure { account_key: "not base64 at all!".to_string(), ..config() };
    assert!(AzureConf { tier_azure: conf }.new_store().is_err());
}

#[test]
fn a_configuration_needs_an_account_one_way_to_sign_in_and_a_container() {
    assert!(AzureConf { tier_azure: config() }.ensure_valid().is_ok());
    let with_principal = admin_types::TierAzure { account_key: String::new(), sp_auth: principal(), ..config() };
    assert!(AzureConf { tier_azure: with_principal }.ensure_valid().is_ok());
    assert!(refusal_of(admin_types::TierAzure { account_name: String::new(), ..config() }).contains("account name"));
    assert!(refusal_of(admin_types::TierAzure { sp_auth: principal(), ..config() }).contains("multiple authentication"));
    assert!(refusal_of(admin_types::TierAzure { account_key: String::new(), ..config() }).contains("no authentication"));
    let partial = admin_types::ServicePrincipalAuth { client_secret: String::new(), ..principal() };
    assert!(refusal_of(admin_types::TierAzure { account_key: String::new(), sp_auth: partial, ..config() }).contains("no authentication"));
    assert!(refusal_of(admin_types::TierAzure { bucket: String::new(), ..config() }).contains("no bucket name"));
}

#[test]
fn a_backend_keeps_the_container_the_prefix_without_its_slash_and_the_access_tier() {
    let backend = new_warm_backend_azure(config(), "BLOB").expect("backend");
    assert_eq!((backend.tier.bucket.as_str(), backend.tier.prefix.as_str(), backend.tier.storage_class.as_str()), ("container", "tier", "Cool"));
}

#[test]
fn a_store_is_built_for_the_default_and_for_a_given_endpoint() {
    for endpoint in ["", "http://127.0.0.1:10000/account", "https://blob.example.com"] {
        let conf = admin_types::TierAzure { endpoint: endpoint.to_string(), ..config() };
        assert!(AzureConf { tier_azure: conf }.new_store().is_ok(), "endpoint {endpoint:?}");
    }
    let service_principal = admin_types::TierAzure { account_key: String::new(), sp_auth: principal(), ..config() };
    assert!(AzureConf { tier_azure: service_principal }.new_store().is_ok());
}

#[test]
fn an_invalid_configuration_builds_no_store() {
    let error = AzureConf { tier_azure: admin_types::TierAzure { bucket: String::new(), ..config() } }.new_store().err().expect("refused");
    assert!(error.to_string().contains("no bucket name"));
    assert!(new_warm_backend_azure(admin_types::TierAzure { account_name: String::new(), ..config() }, "BLOB").is_err());
}

fn over_memory() -> WarmBackendAzure {
    WarmBackendAzure { tier: CloudTier { store: Arc::new(InMemory::new()), bucket: "container".to_string(), prefix: "tier".to_string(), storage_class: String::new() } }
}

fn body(data: &[u8]) -> Box<dyn tokio::io::AsyncRead + Unpin + Send> {
    Box::new(std::io::Cursor::new(data.to_vec()))
}

async fn read_all(mut reader: Box<dyn tokio::io::AsyncRead + Unpin + Send>) -> Vec<u8> {
    let mut data = Vec::new();
    reader.read_to_end(&mut data).await.unwrap();
    data
}

#[tokio::test]
async fn objects_go_up_come_back_in_ranges_and_are_removed() {
    let backend = over_memory();
    assert!(!backend.in_use().await.unwrap());
    backend.put("a", body(b"0123456789"), 10).await.unwrap();
    backend.put_with_meta("b", body(b"abc"), 3, HashMap::from([("k".to_string(), "v".to_string())])).await.unwrap();
    assert!(backend.in_use().await.unwrap());
    let range = WarmBackendGetOpts { start_offset: 2, length: 4 };
    assert_eq!(read_all(backend.get_value("a", RemoteVersionID::default(), range).await.unwrap()).await, b"2345");
    assert_eq!(read_all(backend.get_value("b", RemoteVersionID::default(), WarmBackendGetOpts::default()).await.unwrap()).await, b"abc");
    backend.remove_entries("a", RemoteVersionID::default()).await.unwrap();
    assert!(backend.get_value("a", RemoteVersionID::default(), WarmBackendGetOpts::default()).await.is_err());
}

#[tokio::test]
async fn a_negative_start_offset_is_an_invalid_range() {
    let backend = over_memory();
    backend.put("a", body(b"data"), 4).await.unwrap();
    let error = backend.get_value("a", RemoteVersionID::default(), WarmBackendGetOpts { start_offset: -1, length: 2 }).await.err().expect("refused");
    assert!(s3lite_errkit::find::<_, InvalidRange>(&error).is_some(), "{error:#}");
}
