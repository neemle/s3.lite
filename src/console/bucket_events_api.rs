//! Bucket event notifications and bucket rewind (object listing as of a point in time).
use super::bucket_cfg_api::{sub_get, sub_put};
use super::backend::BackendError;
use super::go_api::{arr, body_json, compact, flag, missing, ok_json, text};
use super::http::{self, ApiResult};
use super::iam_port::Identity;
use super::router::{Call, ConsoleApp};
use super::server_port::{require_ok, ServerReq};
use super::xml_lite::{blocks, element, tag};
use serde_json::{json, Value};

const NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";
const EVENT_MAP: [(&str, &str); 6] = [
    ("put", "s3:ObjectCreated:*"),
    ("delete", "s3:ObjectRemoved:*"),
    ("get", "s3:ObjectAccessed:*"),
    ("replica", "s3:Replication:*"),
    ("ilm", "s3:ObjectTransition:*"),
    ("scanner", "s3:Scanner:*"),
];

/// Cfg is one notification configuration (queue, topic or lambda target).
#[derive(Debug, Clone, PartialEq)]
struct Cfg {
    kind: &'static str,
    id: String,
    arn: String,
    events: Vec<String>,
    prefix: String,
    suffix: String,
}

const KINDS: [(&str, &str); 3] =
    [("QueueConfiguration", "Queue"), ("TopicConfiguration", "Topic"), ("CloudFunctionConfiguration", "CloudFunction")];

fn filter_rule(xml: &str, name: &str) -> String {
    blocks(xml, "FilterRule").iter().find(|r| tag(r, "Name") == name).map(|r| tag(r, "Value")).unwrap_or_default()
}

fn parse_configs(xml: &str) -> Vec<Cfg> {
    let mut out = Vec::new();
    for (outer, inner) in KINDS {
        for b in blocks(xml, outer) {
            out.push(Cfg {
                kind: outer,
                id: tag(&b, "Id"),
                arn: tag(&b, inner),
                events: blocks(&b, "Event"),
                prefix: filter_rule(&b, "prefix"),
                suffix: filter_rule(&b, "suffix"),
            });
        }
    }
    out
}

fn kind_of(arn: &str) -> &'static str {
    match arn.split(':').nth(2).unwrap_or("") {
        "sns" => KINDS[1].0,
        "lambda" => KINDS[2].0,
        _ => KINDS[0].0,
    }
}

fn render_cfg(c: &Cfg) -> String {
    let inner = KINDS.iter().find(|k| k.0 == c.kind).map(|k| k.1).unwrap_or("Queue");
    let mut s = String::new();
    if !c.id.is_empty() {
        s += &element("Id", &c.id);
    }
    s += &element(inner, &c.arn);
    for e in &c.events {
        s += &element("Event", e);
    }
    let rule = |n: &str, v: &str| format!("<FilterRule>{}{}</FilterRule>", element("Name", n), element("Value", v));
    let mut rules = String::new();
    if !c.prefix.is_empty() {
        rules += &rule("prefix", &c.prefix);
    }
    if !c.suffix.is_empty() {
        rules += &rule("suffix", &c.suffix);
    }
    if !rules.is_empty() {
        s += &format!("<Filter><S3Key>{}</S3Key></Filter>", rules);
    }
    format!("<{0}>{1}</{0}>", c.kind, s)
}

fn render_all(cfgs: &[Cfg]) -> String {
    let body: String = cfgs.iter().map(render_cfg).collect();
    format!("<NotificationConfiguration xmlns=\"{}\">{}</NotificationConfiguration>", NS, body)
}

fn console_events(events: &[String]) -> Vec<Value> {
    let known = |e: &str| EVENT_MAP.iter().find(|(_, s3)| e.split(':').take(2).eq(s3.split(':').take(2))).map(|(n, _)| json!(n));
    events.iter().filter_map(|e| known(e)).collect()
}

fn s3_events(names: &[Value]) -> Vec<String> {
    names
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|n| EVENT_MAP.iter().find(|(k, _)| k == &n).map(|(_, s3)| s3.to_string()))
        .collect()
}

async fn load(app: &ConsoleApp, who: &Identity, bucket: &str) -> Result<Vec<Cfg>, super::backend::BackendError> {
    let r = sub_get(app, who, bucket, "notification").await?;
    Ok(parse_configs(&require_ok(r)?.text()))
}

/// list answers `GET /buckets/{bucket_name}/events`.
pub async fn list(app: &ConsoleApp, who: &Identity, bucket: &str) -> ApiResult {
    let cfgs = load(app, who, bucket).await?;
    let items: Vec<Value> = cfgs
        .iter()
        .map(|c| {
            compact(json!({
                "id": c.id, "arn": c.arn, "events": arr(console_events(&c.events)),
                "prefix": c.prefix, "suffix": c.suffix,
            }))
        })
        .collect();
    let total = items.len();
    ok_json(&compact(json!({ "events": arr(items), "total": total })))
}

fn new_cfg(v: &Value) -> Cfg {
    let c = v.get("configuration").cloned().unwrap_or(Value::Null);
    let events = c.get("events").and_then(Value::as_array).cloned().unwrap_or_default();
    let arn = text(&c, "arn");
    Cfg {
        kind: kind_of(&arn),
        id: text(&c, "id"),
        arn,
        events: s3_events(&events),
        prefix: text(&c, "prefix"),
        suffix: text(&c, "suffix"),
    }
}

/// create answers `POST /buckets/{bucket_name}/events` (201).
pub async fn create(app: &ConsoleApp, who: &Identity, bucket: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let cfg = new_cfg(&v);
    if cfg.arn.is_empty() {
        return Ok(missing("arn", "body.configuration"));
    }
    let mut all = load(app, who, bucket).await?;
    if !(flag(&v, "ignoreExisting") && all.iter().any(|c| c.arn == cfg.arn && c.events == cfg.events)) {
        all.push(cfg);
    }
    sub_put(app, who, bucket, "notification", render_all(&all)).await?;
    Ok(http::empty(201))
}

/// remove answers `DELETE /buckets/{bucket_name}/events/{arn}` (204).
pub async fn remove(app: &ConsoleApp, who: &Identity, bucket: &str, arn: &str, call: &mut Call) -> ApiResult {
    let v = match body_json(call, "body").await {
        Ok(v) => v,
        Err(r) => return Ok(r),
    };
    let events = s3_events(v.get("events").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]));
    let (prefix, suffix) = (text(&v, "prefix"), text(&v, "suffix"));
    let mut all = load(app, who, bucket).await?;
    let before = all.len();
    all.retain(|c| !(c.arn == arn && c.events == events && c.prefix == prefix && c.suffix == suffix));
    if all.len() == before {
        let detail = "no notification configuration matched".to_string();
        return Err(BackendError { status: 500, message: super::server_port::DEFAULT_MESSAGE.into(), detail });
    }
    sub_put(app, who, bucket, "notification", render_all(&all)).await?;
    Ok(http::empty(204))
}

// ---- rewind ----------------------------------------------------------------------------------------------

struct Entry {
    key: String,
    version: String,
    modified: String,
    size: i64,
    latest: bool,
    marker: bool,
}

fn parse_entries(xml: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for (name, marker) in [("Version", false), ("DeleteMarker", true)] {
        for b in blocks(xml, name) {
            out.push(Entry {
                key: tag(&b, "Key"),
                version: tag(&b, "VersionId"),
                modified: tag(&b, "LastModified"),
                size: tag(&b, "Size").parse().unwrap_or(0),
                latest: tag(&b, "IsLatest") == "true",
                marker,
            });
        }
    }
    out
}

fn as_of(entries: Vec<Entry>, date: &str) -> Vec<Value> {
    let mut best: std::collections::BTreeMap<String, Entry> = Default::default();
    for e in entries.into_iter().filter(|e| e.modified.as_str() <= date) {
        let newer = best.get(&e.key).map(|b| e.modified > b.modified).unwrap_or(true);
        if newer {
            best.insert(e.key.clone(), e);
        }
    }
    best.into_values()
        .filter(|e| !e.marker)
        .map(|e| {
            compact(json!({
                "last_modified": e.modified, "size": e.size, "version_id": e.version, "name": e.key,
            }))
        })
        .collect()
}

/// rewind answers `GET /buckets/{bucket_name}/rewind/{date}`.
pub async fn rewind(app: &ConsoleApp, who: &Identity, bucket: &str, date: &str, call: &Call) -> ApiResult {
    let req = ServerReq::s3("GET", bucket).q("versions", "").q("delimiter", "/").q("prefix", &call.q("prefix"));
    let xml = require_ok(app.server.send(who, req).await?)?.text();
    let mut items = as_of(parse_entries(&xml), date);
    for p in blocks(&xml, "CommonPrefixes") {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        items.push(json!({ "name": tag(&p, "Prefix"), "last_modified": now }));
    }
    ok_json(&json!({ "objects": arr(items) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_document_round_trips() {
        let cfg = Cfg {
            kind: "QueueConfiguration",
            id: "id1".into(),
            arn: "arn:minio:sqs::x1:webhook".into(),
            events: vec!["s3:ObjectCreated:*".into()],
            prefix: "p/".into(),
            suffix: ".txt".into(),
        };
        let back = parse_configs(&render_all(&[cfg.clone()]));
        assert_eq!(back, vec![cfg]);
        assert_eq!(console_events(&back[0].events), vec![json!("put")]);
        assert_eq!(kind_of("arn:aws:sns:us-east-1:1:t"), "TopicConfiguration");
    }
}
