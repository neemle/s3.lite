//! A bucket with every configuration it can have by itself: its metadata is exported, the settings are removed and the
//! import brings them back.
use crate::admin::{Node, json_of};

const VERSIONING: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";
const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>a</Value></Tag></TagSet></Tagging>";
const POLICY: &str = "{\"Version\":\"2012-10-17\",\"Statement\":[{\"Effect\":\"Allow\",\
    \"Principal\":{\"AWS\":[\"*\"]},\"Action\":[\"s3:GetObject\"],\"Resource\":[\"arn:aws:s3:::vault/*\"]}]}";
const EXPIRY: &str = "<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix>\
    </Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
const ENCRYPTION: &str = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault>\
    <SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const NOTIFICATION: &str = "<NotificationConfiguration><QueueConfiguration><Id>events</Id>\
    <Queue>arn:s3lite:sqs::probe:webhook</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration>\
    </NotificationConfiguration>";
const NO_NOTIFICATION: &str = "<NotificationConfiguration></NotificationConfiguration>";
const LOCK: &str = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention>\
    <Mode>GOVERNANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>";
const QUOTA: &str = "{\"quota\":1048576,\"size\":1048576,\"quotatype\":\"hard\"}";
const NO_QUOTA: &str = "{\"quota\":0,\"size\":0,\"quotatype\":\"hard\"}";

pub async fn metadata(node: &Node<'_>) {
    configure(node).await;
    let export = node.export().await;
    remove(node).await;
    let report = node.import(&export).await;
    restored(node, &report).await;
    let (code, refusal) = node.refused_import(b"no archive").await;
    assert_eq!(code, 400, "{refusal}");
}

async fn configure(node: &Node<'_>) {
    node.s3_done(200, "PUT", "/vault", "").await;
    node.s3_done(200, "PUT", "/vault?versioning", VERSIONING).await;
    node.s3_done(200, "PUT", "/vault?tagging", TAGS).await;
    node.s3_done(204, "PUT", "/vault?policy", POLICY).await;
    node.s3_done(200, "PUT", "/vault?lifecycle", EXPIRY).await;
    node.s3_done(200, "PUT", "/vault?encryption", ENCRYPTION).await;
    node.s3_done(200, "PUT", "/vault?notification", NOTIFICATION).await;
    node.done("PUT", "/buckets/vault/quota", QUOTA).await;
    configure_locked(node).await;
}

async fn configure_locked(node: &Node<'_>) {
    node.locked_bucket("locked").await;
    node.s3_done(200, "PUT", "/locked?object-lock", LOCK).await;
}

async fn remove(node: &Node<'_>) {
    let suspended = VERSIONING.replace("Enabled", "Suspended");
    node.s3_done(200, "PUT", "/vault?versioning", &suspended).await;
    for target in [
        "/vault?tagging",
        "/vault?policy",
        "/vault?lifecycle",
        "/vault?encryption",
    ] {
        node.s3_done(204, "DELETE", target, "").await;
    }
    node.done("PUT", "/buckets/vault/quota", NO_QUOTA).await;
    node.s3_done(200, "PUT", "/vault?notification", NO_NOTIFICATION).await;
    let gone = node.s3_done(200, "GET", "/vault?notification", "").await;
    assert!(!gone.contains("probe:webhook"), "{gone}");
    let unruled = LOCK.replace("<Days>1</Days>", "<Days>2</Days>");
    node.s3_done(200, "PUT", "/locked?object-lock", &unruled).await;
}

async fn restored(node: &Node<'_>, report: &serde_json::Value) {
    configurations_restored(node, report).await;
    limits_restored(node, report).await;
}

async fn configurations_restored(node: &Node<'_>, report: &serde_json::Value) {
    for (target, words) in [
        ("/vault?versioning", "<Status>Enabled</Status>"),
        ("/vault?tagging", "<Key>team</Key><Value>a</Value>"),
        ("/vault?policy", "arn:aws:s3:::vault/*"),
        ("/vault?lifecycle", "<Days>30</Days>"),
        ("/vault?encryption", "<SSEAlgorithm>AES256</SSEAlgorithm>"),
        ("/vault?notification", "arn:s3lite:sqs::probe:webhook"),
    ] {
        holds(node, target, words, report).await;
    }
}

async fn holds(node: &Node<'_>, target: &str, words: &str, report: &serde_json::Value) {
    let text = node.s3_done(200, "GET", target, "").await;
    assert!(text.contains(words), "{target}: {text} after {report}");
}

/// The lock of the other bucket and the quota.
async fn limits_restored(node: &Node<'_>, report: &serde_json::Value) {
    let lock = node.s3_done(200, "GET", "/locked?object-lock", "").await;
    assert!(lock.contains("<Days>1</Days>"), "{lock} after {report}");
    let quota = json_of(&node.done("GET", "/buckets/vault/quota", "").await);
    assert_eq!(quota["quota"], 1_048_576, "{quota} after {report}");
}
