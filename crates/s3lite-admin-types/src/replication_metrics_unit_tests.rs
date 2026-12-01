use crate::{LatencyStat, ProxyMetric, RStat, ReplProxyMetric, SRMetricsSummary, TimedErrStats};
use s3lite_msgp as msgp;
use serde_json::json;
use std::time::Duration;

#[test]
fn a_site_summary_round_trips_aggregate_worker_counts_as_numbers() {
    // The summary adds worker counts from peers, so its totals are wider than an individual node's limits.
    let wire = r#"{"activeWorkers":{"curr":9999999,"avg":10000000,"max":10000008}}"#;
    let summary: SRMetricsSummary = serde_json::from_str(wire).unwrap();
    let encoded = serde_json::to_string(&summary).unwrap();
    let fields: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(fields["activeWorkers"]["avg"].as_f64(), Some(10_000_000.0));
    assert_eq!(fields["activeWorkers"]["curr"].as_i64(), Some(9_999_999));
    assert_eq!(fields["activeWorkers"]["max"].as_i64(), Some(10_000_008));
    assert_eq!(
        serde_json::from_str::<SRMetricsSummary>(&encoded).unwrap().active_workers,
        summary.active_workers
    );
}

#[test]
fn proxy_metrics_from_two_peers_keep_request_and_failure_totals_separate() {
    let east =
        json!({"ptc": 8, "gtc": 7, "rtc": 6, "gc": 30, "hc": 20, "ptf": 2, "gtf": 3, "rtf": 4, "gf": 5, "hf": 6});
    let west =
        json!({"ptc": 4, "gtc": 5, "rtc": 10, "gc": 50, "hc": 10, "ptf": 1, "gtf": 0, "rtf": 3, "gf": 2, "hf": 0});
    let mut combined: ProxyMetric = serde_json::from_value(east).unwrap();
    let west: ProxyMetric = serde_json::from_value(west).unwrap();
    let mut listed = ReplProxyMetric::from(combined.clone());
    listed.add_entry(west.clone().into());
    combined.add(west);
    assert_eq!(listed, ReplProxyMetric::from(combined.clone()));
    assert_eq!(
        serde_json::to_value(&combined).unwrap(),
        json!({
            "putTaggingProxyTotal": 12, "getTaggingProxyTotal": 12, "removeTaggingProxyTotal": 16,
            "getProxyTotal": 80, "headProxyTotal": 30, "putTaggingProxyFailed": 3,
            "getTaggingProxyFailed": 3, "removeTaggingProxyFailed": 7, "getProxyFailed": 7, "headProxyFailed": 6
        })
    );
    let frame = msgp::append_bool(combined.marshal_msg(vec![0xc0]).unwrap(), true);
    let mut receiver = ProxyMetric::default();
    let remainder = receiver.unmarshal_msg(&frame[1..]).unwrap();
    assert_eq!(receiver, combined);
    assert_eq!(msgp::read_bool_bytes(remainder).unwrap(), (true, &[][..]));

    let update = msgp::append_map_header(Vec::new(), 2);
    let update = msgp::append_bool(msgp::append_string(update, "futureFlag"), true);
    let update = msgp::append_uint64(msgp::append_string(update, "gc"), 91);
    assert!(receiver.unmarshal_msg(&update).unwrap().is_empty());
    assert_eq!(receiver.get_total, 91);
    assert_eq!(receiver.put_tag_total, 12);
}

#[test]
fn replication_failure_windows_add_bytes_counts_and_error_labels() {
    let east: TimedErrStats = serde_json::from_value(json!({
        "lastMinute": {"count": 2, "bytes": 128},
        "lastHour": {"count": 4, "bytes": 1024},
        "totals": {"count": 7, "bytes": 4096},
        "errCounts": {"AccessDenied": 1}
    }))
    .unwrap();
    let west = serde_json::from_value(json!({
        "lastMinute": {"count": 3, "bytes": 256},
        "lastHour": {"count": 6, "bytes": 2048},
        "totals": {"count": 9, "bytes": 8192},
        "errCounts": {"AccessDenied": 2}
    }))
    .unwrap();
    let aggregate = east.add_entry(west);
    assert_eq!(aggregate.last_minute, RStat { count: 5.0, bytes: 384 });
    assert_eq!(
        aggregate.last_hour,
        RStat {
            count: 10.0,
            bytes: 3072
        }
    );
    assert_eq!(
        aggregate.totals,
        RStat {
            count: 16.0,
            bytes: 12288
        }
    );
    assert_eq!(aggregate.err_counts["AccessDenied"], 3);

    let framed = msgp::append_string(aggregate.marshal_msg(Vec::new()).unwrap(), "next");
    let mut read = TimedErrStats::default();
    let remaining = read.unmarshal_msg(&framed).unwrap();
    assert_eq!(read, aggregate);
    assert_eq!(
        msgp::read_string_bytes(remaining).unwrap(),
        ("next".to_string(), &[][..])
    );

    let totals = read.totals.marshal_msg(Vec::new()).unwrap();
    let mut read_totals = RStat::default();
    assert!(read_totals.unmarshal_msg(&totals).unwrap().is_empty());
    assert_eq!(read_totals, aggregate.totals);
}

#[test]
fn nil_peer_failure_counts_clear_a_previous_snapshot() {
    let mut snapshot = TimedErrStats {
        err_counts: [("AccessDenied".into(), 3)].into(),
        ..Default::default()
    };
    let nil_counts = msgp::append_nil(msgp::append_string(msgp::append_map_header(Vec::new(), 1), "ErrCounts"));
    assert!(snapshot.unmarshal_msg(&nil_counts).unwrap().is_empty());
    assert!(snapshot.err_counts.is_empty());
    assert!(serde_json::to_value(&snapshot).unwrap().get("errCounts").is_none());

    let bad_counts = msgp::append_bool(
        msgp::append_string(msgp::append_map_header(Vec::new(), 1), "ErrCounts"),
        false,
    );
    assert!(
        snapshot
            .unmarshal_msg(&bad_counts)
            .unwrap_err()
            .to_string()
            .contains("ErrCounts")
    );
}

#[test]
fn replication_latency_preserves_nanoseconds_in_json_and_peer_records() {
    let measured = LatencyStat {
        curr: Duration::from_millis(3),
        avg: Duration::from_micros(1750),
        max: Duration::from_millis(8),
    };
    let json = serde_json::to_value(&measured).unwrap();
    assert_eq!(json, json!({"curr": 3000000, "avg": 1750000, "max": 8000000}));
    assert_eq!(serde_json::from_value::<LatencyStat>(json).unwrap(), measured);

    let encoded = measured.marshal_msg(Vec::new()).unwrap();
    let mut received = LatencyStat::default();
    assert!(received.unmarshal_msg(&encoded).unwrap().is_empty());
    assert_eq!(received, measured);

    let previous = msgp::append_map_header(Vec::new(), 2);
    let previous = msgp::append_duration(msgp::append_string(previous, "curr"), -100);
    let previous = msgp::append_nil(msgp::append_string(previous, "futureWindow"));
    received.unmarshal_msg(&previous).unwrap();
    assert_eq!(received.curr, Duration::ZERO);
    assert_eq!(received.max, measured.max);
}

#[test]
fn peer_metric_decoders_reject_every_incomplete_prefix_of_a_report() {
    let progress = TimedErrStats {
        totals: RStat {
            count: 8.0,
            bytes: 0x1234,
        },
        err_counts: [("AccessDenied".into(), 1)].into(),
        ..Default::default()
    };
    let latency = LatencyStat {
        curr: Duration::from_millis(17),
        ..Default::default()
    };
    let requests = ProxyMetric {
        get_total: 12,
        ..Default::default()
    };
    let frames = [
        progress.encode_msg(Vec::new()),
        latency.encode_msg(Vec::new()),
        requests.encode_msg(Vec::new()),
    ];
    for length in 0..frames[0].len() {
        assert!(
            TimedErrStats::default().unmarshal_msg(&frames[0][..length]).is_err(),
            "failure report at byte {length}"
        );
    }
    for length in 0..frames[1].len() {
        assert!(
            LatencyStat::default().unmarshal_msg(&frames[1][..length]).is_err(),
            "latency report at byte {length}"
        );
    }
    for length in 0..frames[2].len() {
        assert!(
            ProxyMetric::default().unmarshal_msg(&frames[2][..length]).is_err(),
            "proxy report at byte {length}"
        );
    }
}

#[test]
fn an_added_replication_error_field_is_skipped_without_losing_known_counts() {
    let stat = RStat { count: 2.0, bytes: 512 };
    let new_stat = msgp::append_map_header(Vec::new(), 3);
    let new_stat = msgp::append_float64(msgp::append_string(new_stat, "Count"), stat.count);
    let new_stat = msgp::append_int64(msgp::append_string(new_stat, "Bytes"), stat.bytes);
    let new_stat = msgp::append_string(msgp::append_string(new_stat, "StorageClass"), "STANDARD");
    let frame = msgp::append_map_header(Vec::new(), 2);
    let mut frame = msgp::append_uint64(msgp::append_string(frame, "WindowSeconds"), 60);
    frame = msgp::append_string(frame, "Totals");
    frame.extend(new_stat);
    let mut report = TimedErrStats::default();
    assert!(report.unmarshal_msg(&frame).unwrap().is_empty());
    assert_eq!(report.totals, stat);

    let truncated = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "WindowSeconds");
    assert!(TimedErrStats::default().unmarshal_msg(&truncated).is_err());
    assert!(RStat::default().unmarshal_msg(&truncated).is_err());
    assert!(LatencyStat::default().unmarshal_msg(&truncated).is_err());
    assert!(ProxyMetric::default().unmarshal_msg(&truncated).is_err());
}
