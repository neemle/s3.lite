//! The environment hook and what the cache does through it: install-once, default answers, deleting cache blocks.
use super::common::*;
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{set_env, MetacacheEnv};
use std::sync::atomic::Ordering;

#[test]
fn a_second_environment_is_refused_and_the_first_stays() {
    let first = env();
    static OTHER: FakeEnvOther = FakeEnvOther;
    assert!(!set_env(&OTHER), "install-once: the first environment wins");
    assert!(s3lite_metacache::env().object_layer_ready(), "still the first one");
    assert!(first.ready.load(Ordering::SeqCst));
}

struct FakeEnvOther;
impl MetacacheEnv for FakeEnvOther {}

#[tokio::test]
async fn deleting_a_cache_removes_its_block_prefix_through_the_env() {
    let m = metacache { bucket: "eh-del".to_string(), id: "idx".to_string(), ..Default::default() };
    m.delete(&ctx()).await;
    let got: Vec<(String, String)> = env().deleted.lock().unwrap().iter().filter(|(_, p)| p.contains("eh-del")).cloned().collect();
    assert_eq!(got, [(".minio.sys".to_string(), metacachePrefixForID("eh-del", "idx"))]);
}

#[tokio::test]
async fn a_cache_without_bucket_or_id_deletes_nothing() {
    env();
    metacache { bucket: String::new(), id: "x".to_string(), ..Default::default() }.delete(&ctx()).await;
    metacache { bucket: "eh-noid".to_string(), id: String::new(), ..Default::default() }.delete(&ctx()).await;
    let deleted = env().deleted.lock().unwrap().clone();
    let bad = [metacachePrefixForID("", "x"), metacachePrefixForID("eh-noid", "")];
    assert!(deleted.iter().all(|(_, p)| !bad.contains(p)), "a nameless cache must never turn into a delete of a whole prefix: {:?}", deleted);
}
