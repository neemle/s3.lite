//! The GCS warm backend: what a tier configuration must hold to build it, and the calls over a store (the in-memory one).
use base64::Engine;
use super::*;
use std::sync::Arc;
use crate::cmd::{CloudTier, WarmBackendGCS, new_warm_backend_gcs};
use std::collections::HashMap;
use s3lite_ports::cmd::{RemoteVersionID, WarmBackendGetOpts};
use s3lite_admin_types as admin_types;
use object_store::memory::InMemory;
use object_store::ObjectStoreExt;
use tokio::io::AsyncReadExt;

/// A throwaway RSA key (generated for these tests, it opens nothing): the builder parses it when it builds the store.
const TEST_PRIVATE_KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvwIBADANBgkqhkiG9w0BAQEFAASCBKkwggSlAgEAAoIBAQCmqRSp+un39g5b\nxmVbw9w2Y3EBdjoZY09lpp9sGRXFBSjNZ2hn3S/4JyurVUPtfC+n3MCzKwYRFeJ+\n/2/UAL8op35Xdg8hXksF2INPEA5fqLzMJ8vaJ+dLBtxqkOC1JwJxRKiXiRdeGoCr\nclANmISnU9zksXmbvkVP+DAQg4FAbM+IJkZpc4+qZeEDrDCFVTbqbxZLlM35G+mr\nAM2eQ52IS0kuFgbcKnmbzOva31oPBzWIo2/653HCGjyGgdEggdDdUeY/CdVOIy6w\nLtCpXHAYcf37+tw2LiXTLjEH0xCjzK/PAFUaAplOCVNl1xtZi3JE1JMfd8QLvOfY\noeKbKqLpAgMBAAECggEABmjdTxZD1lIDxlrQfiF/wCW97GD4Jg7QOGganIUwdaXX\npmKyPMBgfmo/PzUlyiXrDUkrrhhbAOA3GExJqD0pHO6oKMP1HALs3rovfqRu8RXj\nwPRM3kSHnDaU1pJg2ga4jNOnqkBPAkMBrNZWJte1Tlwm1DLRKwC72LICYzgzid81\niQNrIfExYQnaToEmMDj/2+dAHM6MRqrseAGlvPnHJLLIJPOc5T7xzZ1oq3G4laeG\nBTjSLCMTxGwq71BAo8GDpTm4V57QmbSMpkb2581vH3Isc2NV2brFd5Keeikdl6Ai\nhhnVvinxFXToXjvXuljR4IHaN+78r/jTf8tqbJxQyQKBgQDZy2mrVomj4bqcRyLM\n/gKUj5z2/vb3LhNPyjBuK2joSDaevxapta/fUbMCR7yBW2ARAxcMQQ7unUnD+JKc\nDp6vcJP45o2kcFy1K6WgDTc4t/UtxoeNI0FRbk5YWKuZeL8tzreKoKBoAL7oZA0O\na3XZJAmvXIdTKmkfTPVVsRgB/QKBgQDD5V5JLJPCbCsoQuocpdMbvMVsvQj75Ny1\n0PUqhQiAsRTvhrz0WOxaWM6SSu7XV+BBpYHjWW7kZPXps7/Hu2MdfXaev7ZQzqBm\n2NM2uka9ti4b+Lwoucmd3koHoW7kbhBjJsrqD8koEdLxKa8JnB1lZa67kAiABJHY\nBbcxWVCyXQKBgQCzBb8QNYviB7QKrXZvpgOc9geCB8YdG+SH25y/kjMja+hpyIzq\nZwvvtwo7v5e1hNSMZ0vUqM2LWgK+cV6hpGrPruwS1gBrwGiUCxKTYwmXN67zN5NI\nckhIlTEU8Z3sAxKypo68BpiTpLlH8KXCypYOLM9BM/+QXvYV4n5vN6iSSQKBgQCj\nQ5qdKcXMGBKv73Tmg126lE2GHtZJ+afo8EokMdOwTeXA6263xxTVB4bCbik42EhS\n7fme3X6KY4qASAriD86/WT1veSAdoNgWX0dJKV6j5h3vuhI3bwAVzpmsWmLthr2p\npT8gbB+egZxo2fDD9ZSaWXCTaatr5mMWw0y2mFWlEQKBgQCWOPjAe1jgQRxAk+iO\nLRPzjGqUCRA8oqTjETSRFUtU4g9xAZYEdyxYMpp0JMz0sDb9NeQI84q0hmZRaePZ\nNA53Nyk+QBRClAjmlS64JmdoQTrl3UT053xLBOL8J6L3nIsTU3g2gEjnGIWbb6e1\nxbM4Pw1EBmgH2T/JHin8OyMFQg==\n-----END PRIVATE KEY-----";

fn credentials_json() -> String {
    serde_json::json!({
        "type": "service_account",
        "project_id": "tier-tests",
        "private_key_id": "key-1",
        "private_key": TEST_PRIVATE_KEY,
        "client_email": "tier@tier-tests.iam.gserviceaccount.com",
        "client_id": "1",
        "token_uri": "https://oauth2.googleapis.com/token"
    })
    .to_string()
}

fn config() -> admin_types::TierGCS {
    admin_types::TierGCS {
        name: "ARCHIVE".to_string(),
        creds: base64::engine::general_purpose::URL_SAFE.encode(credentials_json()),
        bucket: "tier-bucket".to_string(),
        prefix: "objects".to_string(),
        storage_class: "NEARLINE".to_string(),
        ..Default::default()
    }
}

async fn failure_of(conf: admin_types::TierGCS) -> String {
    match new_warm_backend_gcs(conf, "ARCHIVE").await {
        Ok(_) => "the backend was built".to_string(),
        Err(error) => error.to_string(),
    }
}

#[tokio::test]
async fn a_tier_with_a_bucket_and_a_service_account_key_builds() {
    let backend = new_warm_backend_gcs(config(), "ARCHIVE").await.expect("backend");
    assert_eq!((backend.tier.bucket.as_str(), backend.tier.prefix.as_str(), backend.tier.storage_class.as_str()), ("tier-bucket", "objects", "NEARLINE"));
}

#[tokio::test]
async fn a_tier_without_credentials_or_bucket_is_refused() {
    assert!(failure_of(admin_types::TierGCS { creds: String::new(), ..config() }).await.contains("empty credentials"));
    assert!(failure_of(admin_types::TierGCS { bucket: String::new(), ..config() }).await.contains("no bucket name"));
}

#[tokio::test]
async fn a_tier_name_that_is_no_header_value_is_refused() {
    let error = new_warm_backend_gcs(config(), "a name
that is no header value").await.err().expect("refused");
    assert!(error.to_string().contains("header"), "{error:#}");
}

#[tokio::test]
async fn credentials_that_are_no_service_account_key_are_refused() {
    let not_base64 = failure_of(admin_types::TierGCS { creds: "%%%".to_string(), ..config() }).await;
    assert_ne!(not_base64, "the backend was built");
    let not_a_key = base64::engine::general_purpose::URL_SAFE.encode("{\"type\":\"service_account\"}");
    assert_ne!(failure_of(admin_types::TierGCS { creds: not_a_key, ..config() }).await, "the backend was built");
    let not_text = base64::engine::general_purpose::URL_SAFE.encode([0xffu8, 0xfe, 0xfd]);
    assert!(failure_of(admin_types::TierGCS { creds: not_text, ..config() }).await.contains("utf-8"));
}

fn over_memory(prefix: &str) -> WarmBackendGCS {
    WarmBackendGCS { tier: CloudTier { store: Arc::new(InMemory::new()), bucket: "tier-bucket".to_string(), prefix: prefix.to_string(), storage_class: String::new() } }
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
    let backend = over_memory("objects");
    let version = backend.put("a", body(b"0123456789"), 10).await.unwrap();
    assert_eq!(version, RemoteVersionID(String::new()), "GCS tiers keep no remote version");
    let metadata = HashMap::from([("k".to_string(), "v".to_string())]);
    backend.put_with_meta("b", body(b"abc"), 3, metadata).await.unwrap();
    assert_eq!(read_all(backend.get_value("a", RemoteVersionID::default(), WarmBackendGetOpts { start_offset: 2, length: 4 }).await.unwrap()).await, b"2345");
    assert_eq!(read_all(backend.get_value("b", RemoteVersionID::default(), WarmBackendGetOpts::default()).await.unwrap()).await, b"abc");
    assert!(backend.in_use().await.unwrap());
    backend.remove_entries("a", RemoteVersionID::default()).await.unwrap();
    assert!(backend.tier.store.get(&object_store::path::Path::from("objects/a")).await.is_err());
}

#[tokio::test]
async fn an_empty_tier_is_not_in_use() {
    assert!(!over_memory("objects").in_use().await.unwrap());
}
