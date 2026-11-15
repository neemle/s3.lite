//! Bucket replication rules (S3 bucket replication configuration, rules pointing at registered remote targets).
use super::backend::{BackendError, BackendResult};
use super::bucket_cfg_api::{sub_get, sub_put};
use super::go_api::{arr, body_json, compact, ok_json, text};
use super::http::{self, ApiResult};
use super::iam_port::Identity;
use super::remote_api::{add_target, min_len, TargetSpec};
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq, DEFAULT_MESSAGE};
use super::xml_lite::{blocks, element, tag};
use serde_json::{json, Value};

const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

/// Rule is one replication rule.
#[derive(Debug, Clone, Default)]
pub struct Rule {
    pub id: String,
    pub enabled: bool,
    pub priority: i64,
    pub delete_markers: bool,
    pub deletes: bool,
    pub existing: bool,
    pub metadata: bool,
    pub prefix: String,
    pub tags: String,
    pub storage_class: String,
    pub arn: String,
}

fn on(xml: &str, outer: &str) -> bool {
    blocks(xml, outer).first().map(|b| tag(b, "Status") == "Enabled").unwrap_or(false)
}

fn rule_tags(b: &str) -> String {
    let tags: Vec<String> = blocks(b, "Tag").iter().map(|t| format!("{}={}", tag(t, "Key"), tag(t, "Value"))).collect();
    tags.join("&")
}

fn parse_rule(b: &str) -> Rule {
    Rule {
        id: tag(b, "ID"),
        enabled: rule_status(b),
        priority: tag(b, "Priority").parse().unwrap_or(0),
        delete_markers: on(b, "DeleteMarkerReplication"),
        deletes: on(b, "DeleteReplication"),
        existing: on(b, "ExistingObjectReplication"),
        metadata: on(b, "ReplicaModifications"),
        prefix: tag(b, "Prefix"),
        tags: rule_tags(b),
        storage_class: tag(b, "StorageClass"),
        arn: tag(b, "Bucket"),
    }
}

/// status_of reads the rule-level status (the first `<Status>` is the rule's).
fn rule_status(b: &str) -> bool {
    let s = b.find("<Status>").map(|i| &b[i + 8..]).unwrap_or("");
    s.starts_with("Enabled")
}

fn parse_rules(xml: &str) -> Vec<Rule> {
    blocks(xml, "Rule").iter().map(|b| parse_rule(b)).collect()
}

fn flag_el(name: &str, on: bool) -> String {
    format!("<{0}>{1}</{0}>", name, element("Status", if on { "Enabled" } else { "Disabled" }))
}

fn filter_doc(r: &Rule) -> String {
    let tags: String = r
        .tags
        .split('&')
        .filter(|t| !t.is_empty())
        .map(|t| {
            let (k, v) = t.split_once('=').unwrap_or((t, ""));
            format!("<Tag>{}{}</Tag>", element("Key", k), element("Value", v))
        })
        .collect();
    if tags.is_empty() {
        format!("<Filter>{}</Filter>", element("Prefix", &r.prefix))
    } else {
        format!("<Filter><And>{}{}</And></Filter>", element("Prefix", &r.prefix), tags)
    }
}

fn rule_doc(r: &Rule) -> String {
    let mut d = element("ID", &r.id) + &element("Status", if r.enabled { "Enabled" } else { "Disabled" });
    d += &element("Priority", &r.priority.to_string());
    d += &flag_el("DeleteMarkerReplication", r.delete_markers);
    d += &flag_el("DeleteReplication", r.deletes);
    let class = if r.storage_class.is_empty() { String::new() } else { element("StorageClass", &r.storage_class) };
    d += &format!("<Destination>{}{}</Destination>", element("Bucket", &r.arn), class);
    d += &filter_doc(r);
    d += &format!("<SourceSelectionCriteria>{}</SourceSelectionCriteria>", flag_el("ReplicaModifications", r.metadata));
    d += &flag_el("ExistingObjectReplication", r.existing);
    format!("<Rule>{}</Rule>", d)
}

fn config_doc(rules: &[Rule]) -> String {
    let role = rules.first().map(|r| r.arn.clone()).unwrap_or_default();
    let body: String = rules.iter().map(rule_doc).collect();
    format!("<ReplicationConfiguration xmlns=\"{}\">{}{}</ReplicationConfiguration>", NS, element("Role", &role), body)
}

fn failure_detail(detail: String) -> BackendError {
    BackendError { status: 500, message: DEFAULT_MESSAGE.into(), detail }
}

/// load reads the replication rules of a bucket (none when no configuration exists).
pub async fn load(app: &ConsoleApp, who: &Identity, bucket: &str) -> BackendResult<Vec<Rule>> {
    let r = sub_get(app, who, bucket, "replication").await?;
    if r.error_code() == "ReplicationConfigurationNotFoundError" {
        return Ok(Vec::new());
    }
    Ok(parse_rules(&require_ok(r)?.text()))
}

/// store writes the rules back (no rules = delete the configuration).
pub async fn store(app: &ConsoleApp, who: &Identity, bucket: &str, rules: &[Rule]) -> BackendResult<()> {
    if rules.is_empty() {
        require_ok(app.server.send(who, ServerReq::s3("DELETE", bucket).q("replication", "")).await?)?;
        return Ok(());
    }
    sub_put(app, who, bucket, "replication", config_doc(rules)).await
}

fn rule_json(r: &Rule, with_metadata: bool) -> Value {
    compact(json!({
        "id": r.id, "status": if r.enabled { "Enabled" } else { "Disabled" }, "priority": r.priority,
        "delete_marker_replication": r.delete_markers, "deletes_replication": r.deletes,
        "existingObjects": r.existing, "metadata_replication": with_metadata && r.metadata, "prefix": r.prefix,
        "tags": r.tags, "storageClass": r.storage_class, "destination": { "bucket": r.arn },
    }))
}

/// list answers `GET /buckets/{bucket_name}/replication`.
pub async fn list(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let rules = load(app, who, bucket).await?;
    ok_json(&json!({ "rules": arr(rules.iter().map(|r| rule_json(r, false)).collect()) }))
}

/// get answers `GET /buckets/{bucket_name}/replication/{rule_id}`.
pub async fn get(app: &ConsoleApp, who: &Identity, bucket: &str, id: &str) -> ApiResult {
    let rules = load(app, who, bucket).await?;
    let rule = rules.iter().find(|r| r.id == id).ok_or_else(|| failure_detail("no rule is set with this ID".into()))?;
    ok_json(&rule_json(rule, true))
}

fn apply_edit(rule: &mut Rule, v: &Value) {
    let b = |k: &str| v.get(k).and_then(Value::as_bool);
    rule.enabled = b("ruleState").unwrap_or(rule.enabled);
    rule.prefix = text(v, "prefix");
    rule.tags = text(v, "tags");
    rule.priority = v.get("priority").and_then(Value::as_i64).unwrap_or(rule.priority);
    rule.storage_class = text(v, "storageClass");
    rule.delete_markers = b("replicateDeleteMarkers").unwrap_or(false);
    rule.deletes = b("replicateDeletes").unwrap_or(false);
    rule.metadata = b("replicateMetadata").unwrap_or(false);
    rule.existing = b("replicateExistingObjects").unwrap_or(false);
    if !text(v, "arn").is_empty() {
        rule.arn = text(v, "arn");
    }
}

/// update answers `PUT /buckets/{bucket_name}/replication/{rule_id}` (201).
pub async fn update(app: &ConsoleApp, who: &Identity, bucket: &str, id: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let mut rules = load(app, who, bucket).await?;
    let missing = || failure_detail(format!("error modifying replication for bucket: rule with ID {} not found in replication configuration", id));
    apply_edit(rules.iter_mut().find(|r| r.id == id).ok_or_else(missing)?, &v);
    store(app, who, bucket, &rules).await?;
    Ok(http::empty(201))
}

async fn remove_ids(app: &ConsoleApp, who: &Identity, bucket: &str, ids: &[String]) -> BackendResult<()> {
    let mut rules = load(app, who, bucket).await?;
    for id in ids {
        let at = rules.iter().position(|r| &r.id == id);
        let at = at.ok_or_else(|| failure_detail(format!("rule with ID {} not found in replication configuration", id)))?;
        rules.remove(at);
    }
    store(app, who, bucket, &rules).await
}

/// remove answers `DELETE /buckets/{bucket_name}/replication/{rule_id}` (204).
pub async fn remove(app: &ConsoleApp, who: &Identity, bucket: &str, id: &str) -> ApiResult {
    remove_ids(app, who, bucket, &[id.to_string()]).await?;
    Ok(http::empty(204))
}

/// remove_all answers `DELETE /buckets/{bucket_name}/delete-all-replication-rules` (204).
pub async fn remove_all(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    store(app, who, bucket, &[]).await?;
    Ok(http::empty(204))
}

/// remove_selected answers `DELETE /buckets/{bucket_name}/delete-selected-replication-rules` (204).
pub async fn remove_selected(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let ids: Vec<String> = v.get("rules").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    remove_ids(app, who, bucket, &ids).await?;
    Ok(http::empty(204))
}

fn new_rule_id() -> String {
    use rand::RngCore;
    let mut raw = [0u8; 10];
    rand::thread_rng().fill_bytes(&mut raw);
    hex::encode(raw)
}

fn new_rule(v: &Value, arn: &str, priority: i64) -> Rule {
    let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
    Rule {
        id: new_rule_id(),
        enabled: true,
        priority,
        delete_markers: b("replicateDeleteMarkers"),
        deletes: b("replicateDeletes"),
        existing: b("replicateExistingObjects"),
        metadata: b("replicateMetadata"),
        prefix: text(v, "prefix"),
        tags: text(v, "tags"),
        storage_class: text(v, "storageClass"),
        arn: arn.to_string(),
    }
}

async fn replicate_one(app: &ConsoleApp, who: &Identity, v: &Value, rel: &Value, n: i64) -> BackendResult<()> {
    let (origin, dest) = (text(rel, "originBucket"), text(rel, "destinationBucket"));
    let spec = TargetSpec {
        access_key: text(v, "accessKey"),
        secret_key: text(v, "secretKey"),
        url: text(v, "targetURL"),
        region: text(v, "region"),
        target_bucket: dest,
        sync: text(v, "syncMode") == "sync",
        bandwidth: v.get("bandwidth").and_then(Value::as_i64).unwrap_or(0),
        health_secs: v.get("healthCheckPeriod").and_then(Value::as_i64).unwrap_or(0),
    };
    let arn = add_target(app, who, &origin, &spec).await?;
    let mut rules = load(app, who, &origin).await?;
    let wanted = v.get("priority").and_then(Value::as_i64).filter(|p| *p > 0).unwrap_or(n);
    let priority = wanted.max(rules.iter().map(|r| r.priority).max().unwrap_or(0) + 1);
    rules.push(new_rule(v, &arn, priority));
    store(app, who, &origin, &rules).await
}

/// set_multi answers `POST /buckets-replication`: one target + rule per bucket relation.
pub async fn set_multi(app: &ConsoleApp, who: &Identity, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    if let Some(r) = min_len(&v, "accessKey", 3).or_else(|| min_len(&v, "secretKey", 8)) {
        return Ok(r);
    }
    let relations = v.get("bucketsRelation").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut state = Vec::new();
    for (i, rel) in relations.iter().enumerate() {
        let err = replicate_one(app, who, &v, rel, i as i64 + 1).await.err().map(|e| e.detail).unwrap_or_default();
        state.push(compact(json!({
            "originBucket": text(rel, "originBucket"), "targetBucket": text(rel, "destinationBucket"), "errorString": err,
        })));
    }
    ok_json(&json!({ "replicationState": arr(state) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_document_round_trips() {
        let rule = Rule {
            id: "r1".into(),
            enabled: true,
            priority: 3,
            delete_markers: true,
            deletes: false,
            existing: true,
            metadata: true,
            prefix: "p/".into(),
            tags: "a=b&c=d".into(),
            storage_class: "STANDARD".into(),
            arn: "arn:minio:replication:us-east-1:x:dst".into(),
        };
        let back = parse_rules(&config_doc(&[rule.clone()]));
        assert_eq!(back.len(), 1);
        let b = &back[0];
        assert_eq!((b.id.as_str(), b.enabled, b.priority), ("r1", true, 3));
        assert_eq!((b.delete_markers, b.deletes, b.existing, b.metadata), (true, false, true, true));
        assert_eq!((b.prefix.as_str(), b.tags.as_str(), b.arn.as_str()), ("p/", "a=b&c=d", rule.arn.as_str()));
    }
}
