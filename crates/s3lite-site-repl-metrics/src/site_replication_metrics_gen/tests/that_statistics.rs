use crate::{SRStatus, admin_types, msgp};
use parking_lot::RwLock as PLRwLock;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use crate::site_replication_metrics_gen::tests::summary_metric::{busy_stats, field_names, new_stats, one_field};

#[test]
fn a_status_that_is_cut_short_or_mistyped_is_refused() {
    let full = busy_stats().status_by_deployment.read()["dep-2"].marshal_msg(Vec::new()).unwrap();
    for length in 0..full.len() {
        assert!(SRStatus::default().unmarshal_msg(&full[..length]).is_err(), "{length} of {} bytes", full.len());
    }

    let text = msgp::append_string(Vec::new(), "x");
    let number = msgp::append_int64(Vec::new(), 1);
    for (name, field, wrong_value) in [
        ("ReplicatedSize", "ReplicatedSize", &text),
        ("ReplicatedCount", "ReplicatedCount", &text),
        ("Endpoint", "Endpoint", &number),
        ("Secure", "Secure", &text),
        ("Failed", "Failed", &number),
        ("Latency", "Latency", &number),
        ("lt", "XferRateLrg", &number),
        ("st", "XferRateSml", &number),
    ] {
        let error = SRStatus::default().unmarshal_msg(&one_field(name, wrong_value)).unwrap_err();
        assert!(error.to_string().ends_with(&format!(" at {field}")), "{name}: {error}");
    }
    assert!(SRStatus::default().unmarshal_msg(&number).is_err(), "not a map");
}

#[test]
fn the_statistics_of_a_site_survive_the_trip_and_replace_what_the_reader_held() {
    let original = busy_stats();
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    assert_eq!(field_names(&bytes), ["ReplicaSize", "ReplicaCount", "M"]);

    let back = new_stats();
    back.status_by_deployment.write().insert("stale".to_string(), SRStatus::default());
    let mut reader = back.clone();
    assert!(reader.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!((back.replica_size.load(Ordering::SeqCst), back.replica_count.load(Ordering::SeqCst)), (100, 2));
    let statuses = back.status_by_deployment.read();
    assert_eq!(statuses.keys().cloned().collect::<std::collections::BTreeSet<_>>(), ["dep-2", "dep-3"].map(String::from).into_iter().collect());
    let originals = original.status_by_deployment.read();
    for deployment in ["dep-2", "dep-3"] {
        assert_eq!(statuses[deployment].marshal_msg(Vec::new()).unwrap(), originals[deployment].marshal_msg(Vec::new()).unwrap(), "{deployment}");
    }
}

#[test]
fn the_statistics_keep_what_the_message_does_not_carry_and_drop_the_targets_that_are_nil() {
    let stats = busy_stats();
    let mut message = msgp::append_map_header(Vec::new(), 1);
    message = msgp::append_string(message, "ReplicaSize");
    message = msgp::append_int64(message, 5);
    let mut reader = stats.clone();
    assert!(reader.unmarshal_msg(&message).unwrap().is_empty());
    assert_eq!((stats.replica_size.load(Ordering::SeqCst), stats.replica_count.load(Ordering::SeqCst)), (5, 2), "the count is not in the message");
    assert_eq!(stats.status_by_deployment.read().len(), 2, "the targets are not in the message");

    // {"FromTheFuture": 1, "ReplicaCount": 8, "M": {"dep-2": nil, "dep-9": {}}}
    let mut message = msgp::append_map_header(Vec::new(), 3);
    message = msgp::append_string(message, "FromTheFuture");
    message = msgp::append_int64(message, 1);
    message = msgp::append_string(message, "ReplicaCount");
    message = msgp::append_int64(message, 8);
    message = msgp::append_string(message, "M");
    message = msgp::append_map_header(message, 2);
    message = msgp::append_string(message, "dep-2");
    message = msgp::append_nil(message);
    message = msgp::append_string(message, "dep-9");
    message = SRStatus::default().marshal_msg(message).unwrap();
    message.extend_from_slice(b"tail");
    assert_eq!(reader.unmarshal_msg(&message).unwrap(), b"tail");
    assert_eq!(stats.replica_count.load(Ordering::SeqCst), 8);
    let statuses = stats.status_by_deployment.read();
    assert_eq!(statuses.keys().cloned().collect::<Vec<_>>(), ["dep-9"], "a nil target is dropped, the others replace the old ones");
}

#[test]
fn statistics_that_are_cut_short_or_mistyped_are_refused_and_leave_the_reader_as_it_was() {
    let bytes = busy_stats().marshal_msg(Vec::new()).unwrap();
    for length in 0..bytes.len() {
        let stats = busy_stats();
        let mut reader = stats.clone();
        assert!(reader.unmarshal_msg(&bytes[..length]).is_err(), "{length} of {} bytes", bytes.len());
        assert_eq!(stats.replica_size.load(Ordering::SeqCst), 100, "{length}: nothing is stored from a message that fails");
        assert_eq!(stats.status_by_deployment.read().len(), 2);
    }
    let text = msgp::append_string(Vec::new(), "x");
    for name in ["ReplicaSize", "ReplicaCount", "M"] {
        let error = new_stats().unmarshal_msg(&one_field(name, &text)).unwrap_err();
        assert!(error.to_string().ends_with(&format!(" at {name}")), "{name}: {error}");
    }
    let mut reader = new_stats();
    assert!(reader.unmarshal_msg(&[0x01]).is_err(), "not a map");
    let mut bad_target = msgp::append_map_header(Vec::new(), 1);
    bad_target = msgp::append_string(bad_target, "dep-2");
    bad_target = msgp::append_int64(bad_target, 1);
    let error = reader.unmarshal_msg(&one_field("M", &bad_target)).unwrap_err();
    assert!(error.to_string().ends_with(" at M"), "{error}");
}
