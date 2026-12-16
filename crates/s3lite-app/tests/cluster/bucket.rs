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
const NOTIFICATION: &str = "<NotificationConfiguration></NotificationConfiguration>";
const QUOTA: &str = "{\"quota\":1048576,\"size\":1048576,\"quotatype\":\"hard\"}";
const NO_QUOTA: &str = "{\"quota\":0,\"size\":0,\"quotatype\":\"hard\"}";

pub async fn metadata(node: &Node<'_>) {
    configure(node).await;
    let export = node.export().await;
    remove(node).await;
    let report = node.import(&export).await;
    restored(node, &report).await;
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
}

async fn restored(node: &Node<'_>, report: &serde_json::Value) {
    for (target, words) in [
        ("/vault?versioning", "<Status>Enabled</Status>"),
        ("/vault?tagging", "<Key>team</Key><Value>a</Value>"),
        ("/vault?policy", "arn:aws:s3:::vault/*"),
        ("/vault?lifecycle", "<Days>30</Days>"),
        ("/vault?encryption", "<SSEAlgorithm>AES256</SSEAlgorithm>"),
        ("/vault?notification", "<NotificationConfiguration"),
    ] {
        let text = node.s3_done(200, "GET", target, "").await;
        assert!(text.contains(words), "{target}: {text} after {report}");
    }
    let quota = json_of(&node.done("GET", "/buckets/vault/quota", "").await);
    assert_eq!(quota["quota"], 1_048_576, "{quota} after {report}");
}
