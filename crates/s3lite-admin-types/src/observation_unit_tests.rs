use crate::internal::pubsub::Maskable;
use crate::logger::{self, LogKind, LogMask};
use crate::trace::*;
use serde_json::json;
use std::time::Duration;

#[test]
fn each_trace_query_flag_selects_its_own_named_stream() {
    for (query, mask, name) in [
        ("s3", TRACE_S3, "s3"),
        ("internal", TRACE_INTERNAL, "internal"),
        ("storage", TRACE_STORAGE, "storage"),
        ("os", TRACE_OS, "os"),
        ("scanner", TRACE_SCANNER, "scanner"),
        ("decom", TRACE_DECOMMISSION, "decommission"),
        ("healing", TRACE_HEALING, "healing"),
        ("batch-replication", TRACE_BATCH_REPLICATION, "batch-replication"),
        ("batch-keyrotation", TRACE_BATCH_KEY_ROTATION, "batch-keyrotation"),
        ("batch-expire", TRACE_BATCH_EXPIRE, "batch-expire"),
        ("rebalance", TRACE_REBALANCE, "rebalance"),
        ("replication-resync", TRACE_REPLICATION_RESYNC, "replication-resync"),
        ("bootstrap", TRACE_BOOTSTRAP, "bootstrap"),
        ("ilm", TRACE_ILM, "ilm"),
        ("kms", TRACE_KMS, "kms"),
    ] {
        let mut options = ServiceTraceOpts::default();
        options
            .parse_form(&|key| {
                if key == query {
                    "true".to_string()
                } else {
                    String::new()
                }
            })
            .unwrap();
        assert_eq!(options.trace_types(), mask, "{query}");
        assert!(mask.single_type());
        assert_eq!(mask.to_string(), name);
    }

    let mut options = ServiceTraceOpts::default();
    options
        .parse_form(&|key| match key {
            "s3" | "storage" | "err" => "true".into(),
            "threshold" => "120ms".into(),
            _ => String::new(),
        })
        .unwrap();
    assert_eq!(options.threshold, Duration::from_millis(120));
    assert!(options.only_errors);
    let selected = options.trace_types();
    assert_eq!(selected, TRACE_S3 | TRACE_STORAGE);
    assert!(!selected.single_type());
    assert!(selected.includes(TRACE_S3 | TRACE_STORAGE));
    assert!(selected.overlaps(TRACE_INTERNAL | TRACE_S3));
    assert_eq!(selected & !TRACE_STORAGE, TRACE_S3);
    assert_eq!(selected.string(), "");
    let mut merged = TraceType::default();
    merged.from_uint64(TRACE_S3.mask());
    merged.merge(TRACE_STORAGE);
    merged |= TRACE_INTERNAL;
    assert_eq!(Maskable::mask(&merged), (selected | TRACE_INTERNAL).mask());

    assert!(
        options
            .parse_form(&|key| if key == "threshold" {
                "soon".into()
            } else {
                String::new()
            })
            .is_err()
    );
}

#[test]
fn an_http_trace_round_trips_status_body_headers_and_custom_labels() {
    let trace: TraceInfo = serde_json::from_value(json!({
        "type": TRACE_S3.mask(),
        "nodename": "node-a",
        "bytes": 3,
        "dur": 1500000,
        "custom": {"region": "eu-west-3", "pool": "archive"},
        "http": {
            "request": {"method": "GET", "path": "/photos/one", "headers": {"x-route": ["p1", "p2"]}},
            "response": {"statuscode": 206, "body": "AAEC"}
        }
    }))
    .unwrap();
    assert_eq!(trace.duration, Duration::from_micros(1500));
    assert_eq!(trace.mask(), Maskable::mask(&trace));
    let http = trace.http.as_ref().unwrap();
    assert_eq!(http.resp_info.body, [0, 1, 2]);
    assert_eq!(
        http.req_info
            .headers
            .get_all("x-route")
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect::<Vec<_>>(),
        ["p1", "p2"]
    );
    let wire = serde_json::to_string(&trace).unwrap();
    assert!(wire.contains(r#""custom":{"pool":"archive","region":"eu-west-3"}"#));
    assert!(wire.contains(r#""headers":{"X-Route":["p1","p2"]}"#));
    assert!(wire.contains(r#""body":"AAEC","statuscode":206"#));
    assert_eq!(serde_json::from_str::<TraceInfo>(&wire).unwrap(), trace);
}

#[test]
fn trace_adapters_accept_nil_fields_and_report_invalid_http_data() {
    let nil: TraceRequestInfo = serde_json::from_value(json!({"headers": null, "body": null})).unwrap();
    assert!(nil.headers.is_empty() && nil.body.is_empty());
    let nil_value: TraceRequestInfo = serde_json::from_value(json!({"headers": {"x-route": null}})).unwrap();
    assert!(nil_value.headers.is_empty());
    let encoded = serde_json::to_value(TraceInfo::default()).unwrap();
    assert!(encoded.get("bytes").is_none());
    assert!(encoded.get("http").is_none());

    assert!(serde_json::from_value::<TraceRequestInfo>(json!({"headers": {"invalid header": ["a"]}})).is_err());
    assert!(serde_json::from_value::<TraceRequestInfo>(json!({"headers": {"x-route": ["\n"]}})).is_err());
    assert!(serde_json::from_value::<TraceResponseInfo>(json!({"body": "!"})).is_err());
    assert!(serde_json::from_value::<TraceResponseInfo>(json!({"body": [1, 2]})).is_err());
    assert!(serde_json::from_value::<TraceRequestInfo>(json!({"headers": {"x-route": "denied"}})).is_err());
    assert!(serde_json::from_value::<TraceInfo>(json!({"custom": {"status": 200}})).is_err());
    assert!(serde_json::from_value::<TraceInfo>(json!({"dur": "2ms"})).is_err());
    assert_eq!(
        serde_json::from_value::<TraceInfo>(json!({"dur": -50}))
            .unwrap()
            .duration,
        Duration::ZERO
    );
}

#[test]
fn console_filtering_uses_the_requested_log_kind_node_and_timestamp() {
    for (name, expected) in [
        (logger::LOG_KIND_SRV.get(), logger::LOG_MASK_SRV),
        (logger::LOG_KIND_APPLICATION, logger::LOG_MASK_APPLICATION),
        (logger::LOG_KIND_FATAL, logger::LOG_MASK_FATAL),
        (logger::LOG_KIND_WARNING, logger::LOG_MASK_WARNING),
        (logger::LOG_KIND_ERROR, logger::LOG_MASK_ERROR),
        (logger::LOG_KIND_EVENT, logger::LOG_MASK_EVENT),
        (logger::LOG_KIND_INFO, logger::LOG_MASK_INFO),
        (logger::LOG_KIND_ALL, logger::LOG_MASK_ALL),
    ] {
        let kind = LogKind::from(name.to_string());
        assert_eq!(kind.string(), name);
        assert_eq!(kind.log_mask(), expected);
    }

    let all = LogKind::from("ALL").log_mask();
    assert_eq!(all.to_string(), "s3lite,application,fatal,warning,error,event,info");
    assert_eq!(logger::LOG_MASK_ERROR.to_string(), "error");
    assert_eq!(LogMask::default(), 0_i32);
    assert_eq!(LogMask::default(), 0_i64);
    assert_eq!(LogMask::default(), 0_u64);
    assert_eq!(all.mask(), Maskable::mask(&all));

    let log: logger::log::Info = serde_json::from_value(json!({
        "level": "WARNING", "node": "Node-A", "time": "2026-12-01T04:00:00Z", "ConsoleMsg": "disk busy"
    }))
    .unwrap();
    assert_eq!(log.mask(), Maskable::mask(&log));
    assert!(log.send_log("node-a", all));
    assert!(log.send_log("", all));
    assert!(!log.send_log("node-b", all));
    assert!(!log.send_log("node-a", logger::LOG_MASK_INFO));
    let mut unset = log;
    unset.entry.time = Default::default();
    assert!(!unset.send_log("node-a", all));
}

#[test]
fn the_audit_api_preserves_status_and_byte_counts_while_omitting_unset_fields() {
    let empty = serde_json::to_value(logger::audit::Entry::default()).unwrap();
    assert_eq!(empty["api"], json!({"rx": 0, "tx": 0}));
    assert!(empty.get("requestID").is_none());
    let trace: logger::audit::Entry = serde_json::from_value(json!({
        "event": "GetObject", "trigger": "incoming", "requestID": "REQ3",
        "api": {"statusCode": 206, "rx": 12, "tx": 48, "txHeaders": 20}
    }))
    .unwrap();
    let rendered = serde_json::to_value(trace).unwrap();
    assert_eq!(rendered["api"]["statusCode"], 206);
    assert_eq!(rendered["api"]["txHeaders"], 20);
    assert_eq!(rendered["requestID"], "REQ3");
}
