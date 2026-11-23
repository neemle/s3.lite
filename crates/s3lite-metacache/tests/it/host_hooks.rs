//! The host and what the cache does through it: options without a host, deleting cache blocks.
use crate::common::{ctx, deleted, env, opts};
use s3lite_metacache::cmd::metacache;
use s3lite_metacache::cmd::metacache_set::{ListPathOptions, metacache_prefix_for_id};
use s3lite_ports::ports::storage::StorageAPI;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::{DefaultMetacacheHost, MetacacheHost};
use std::sync::atomic::Ordering;

#[test]
fn options_answer_from_the_host_they_were_built_with_and_default_without_one() {
    let with = opts("eh-opts");
    assert!(with.host().object_layer_ready(), "the fake host of this binary is ready");
    assert!(env().ready.load(Ordering::SeqCst));
    let without = ListPathOptions::default();
    assert!(without.host.is_none());
    assert!(!without.host().object_layer_ready(), "options decoded from a peer carry no host: pre-start defaults");
    assert!(!DefaultMetacacheHost.debug_log());
}

#[test]
fn the_host_is_not_part_of_the_wire_format() {
    let json = serde_json::to_string(&opts("eh-wire")).unwrap();
    assert!(!json.contains("host"), "{json}");
    let back: ListPathOptions = serde_json::from_str(&json).unwrap();
    assert!(back.host.is_none());
    assert_eq!(back.bucket, "eh-wire");
}

#[tokio::test]
async fn deleting_a_cache_removes_its_block_prefix_through_the_env() {
    let metacache = Metacache { bucket: "eh-del".to_string(), id: "idx".to_string(), ..Default::default() };
    metacache.delete(&ctx(), env()).await;
    let got: Vec<(String, String)> = env().deleted.lock().unwrap().iter().filter(|(_, path)| path.contains("eh-del")).cloned().collect();
    assert_eq!(got, [(".minio.sys".to_string(), metacache_prefix_for_id("eh-del", "idx"))]);
}

#[tokio::test]
async fn a_cache_without_bucket_or_id_deletes_nothing() {
    env();
    Metacache { bucket: String::new(), id: "x".to_string(), ..Default::default() }.delete(&ctx(), env()).await;
    Metacache { bucket: "eh-noid".to_string(), id: String::new(), ..Default::default() }.delete(&ctx(), env()).await;
    let deleted = env().deleted.lock().unwrap().clone();
    let bad = [metacache_prefix_for_id("", "x"), metacache_prefix_for_id("eh-noid", "")];
    assert!(deleted.iter().all(|(_, path)| !bad.contains(path)), "a nameless cache must never turn into a delete of a whole prefix: {deleted:?}");
}
