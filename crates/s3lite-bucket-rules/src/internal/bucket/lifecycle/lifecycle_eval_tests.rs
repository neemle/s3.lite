use super::*;
use crate::internal::bucket::{object::lock, replication};
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;

fn utc(text: &str) -> Timestamp {
    Timestamp(
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&chrono::Utc),
    )
}

fn lifecycle(rules: &str) -> Lifecycle {
    let xml = format!("<LifecycleConfiguration>{rules}</LifecycleConfiguration>");
    Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).unwrap()
}

fn rule(id: &str, elements: &str) -> String {
    format!("<Rule><ID>{id}</ID><Status>Enabled</Status>{elements}</Rule>")
}

fn object() -> ObjectOpts {
    ObjectOpts {
        name: "reports/2026/audit.csv".into(),
        mod_time: utc("2026-11-20T12:00:00Z"),
        size: 64,
        version_id: "00000000-0000-0000-0000-000000000001".into(),
        num_versions: 1,
        is_latest: true,
        ..Default::default()
    }
}

#[test]
fn lifecycle_prefers_due_expiration_and_predicts_the_next_future_action() {
    let expire = rule("expire", "<Expiration><Days>10</Days></Expiration>");
    let move_cold = rule(
        "cold",
        "<Transition><Days>2</Days><StorageClass>COLD</StorageClass></Transition>",
    );
    let object = object();
    let now = utc("2026-12-02T00:00:00Z");
    for xml in [format!("{expire}{move_cold}"), format!("{move_cold}{expire}")] {
        let policy = lifecycle(&xml);
        let event = policy.eval(&object, now, 0);
        assert_eq!(event.action, DELETE_ACTION);
        assert_eq!(event.rule_id, "expire");
        let ahead = policy.eval(&object, zero_time(), 0);
        assert_eq!(ahead.action, TRANSITION_ACTION);
        assert_eq!(ahead.storage_class, "COLD");
        assert_eq!(ahead.due, utc("2026-11-23T00:00:00Z"));
    }
    let policy = lifecycle(&format!("{expire}{move_cold}"));
    let mut headers = http::HeaderMap::new();
    policy.set_prediction_headers(&mut headers, &object);
    assert_eq!(
        headers[xhttp::SRV_TRANSITION.get()],
        r#"transition-date="Mon, 23 Nov 2026 00:00:00 GMT", rule-id="cold""#
    );
    assert!(policy.has_active_rules("reports/"));

    let moved = ObjectOpts {
        transition_status: TRANSITION_COMPLETE.into(),
        ..object.clone()
    };
    headers.clear();
    policy.set_prediction_headers(&mut headers, &moved);
    assert_eq!(
        headers[xhttp::AMZ_EXPIRATION],
        r#"expiry-date="Tue, 01 Dec 2026 00:00:00 GMT", rule-id="expire""#
    );
    assert_eq!(policy.eval(&object, utc("2026-11-22T23:59:59Z"), 0).action, NONE_ACTION);
    assert_eq!(policy.eval(&ObjectOpts::default(), now, 0).action, NONE_ACTION);
    assert_eq!(
        policy
            .eval(
                &ObjectOpts {
                    name: String::new(),
                    ..object.clone()
                },
                now,
                0
            )
            .action,
        NONE_ACTION
    );

    let tie = rule(
        "refreeze",
        "<Transition><Days>2</Days><StorageClass>ARCHIVE</StorageClass></Transition>",
    );
    let twin = lifecycle(&format!("{move_cold}{tie}"));
    assert_eq!(twin.eval(&object, zero_time(), 0).due, utc("2026-11-23T00:00:00Z"));
    let farther = rule(
        "later",
        "<Transition><Days>3</Days><StorageClass>COLDER</StorageClass></Transition>",
    );
    assert_eq!(
        lifecycle(&format!("{move_cold}{farther}"))
            .eval(&object, zero_time(), 0)
            .rule_id,
        "cold"
    );
}

#[test]
fn lifecycle_filters_object_size_tags_and_prefix_before_scheduling() {
    let rule = rule(
        "filtered",
        "<Filter><And><Prefix>reports/</Prefix><Tag><Key>team</Key><Value>audit</Value></Tag><ObjectSizeGreaterThan>8</ObjectSizeGreaterThan></And></Filter><Expiration><Date>2026-11-21T00:00:00Z</Date></Expiration>",
    );
    let disabled = "<Rule><ID>disabled</ID><Status>Disabled</Status><Expiration><Days>1</Days></Expiration></Rule>";
    let policy = lifecycle(&format!("{disabled}{rule}"));
    assert!(policy.has_active_rules("reports"));
    assert!(policy.has_active_rules("reports/2026/"));
    assert!(!policy.has_active_rules("photos/"));
    assert!(policy.has_active_rules(""));
    assert!(policy.has_expiry());
    let now = utc("2026-11-30T00:00:00Z");
    let mut object = object();
    assert_eq!(policy.eval(&object, now, 0).action, NONE_ACTION);
    object.user_tags = "team=audit".into();
    object.size = 8;
    assert_eq!(policy.eval(&object, now, 0).action, NONE_ACTION);
    object.size = 9;
    assert_eq!(policy.eval(&object, now, 0).action, DELETE_ACTION);
    assert_eq!(policy.eval(&object, utc("2026-11-20T00:00:00Z"), 0).action, NONE_ACTION);
    object.name = "photos/audit.jpg".into();
    assert_eq!(policy.eval(&object, now, 0).action, NONE_ACTION);
    let bad_header = lifecycle(
        "<Rule><ID>split&#xA;value</ID><Status>Enabled</Status><Expiration><Days>1</Days></Expiration></Rule>",
    );
    let mut headers = http::HeaderMap::new();
    bad_header.set_prediction_headers(&mut headers, &object);
    assert!(headers.is_empty());
    Lifecycle::default().set_prediction_headers(&mut headers, &object);
    assert!(headers.is_empty());
}

#[test]
fn lifecycle_handles_delete_markers_and_expired_restores_separately() {
    let now = utc("2026-11-30T00:00:00Z");
    let mut marker = ObjectOpts {
        delete_marker: true,
        size: 0,
        ..object()
    };
    let expired_marker = lifecycle(&rule(
        "empty-marker",
        "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
    ));
    assert!(expired_marker.has_active_rules("reports/"));
    let event = expired_marker.eval(&marker, now, 0);
    assert_eq!(event.action, DELETE_VERSION_ACTION);
    assert_eq!(event.due, now);
    marker.num_versions = 2;
    assert_eq!(expired_marker.eval(&marker, now, 0).action, NONE_ACTION);
    let marker_expiration = lifecycle(&rule(
        "marker-age",
        "<Filter><ObjectSizeGreaterThan>1</ObjectSizeGreaterThan></Filter><DelMarkerExpiration><Days>3</Days></DelMarkerExpiration>",
    ));
    assert!(marker_expiration.has_active_rules("reports/"));
    assert_eq!(
        marker_expiration.eval(&marker, now, 0).action,
        DEL_MARKER_DELETE_ALL_VERSIONS_ACTION
    );
    assert_eq!(
        marker_expiration.eval(&marker, utc("2026-11-22T00:00:00Z"), 0).action,
        NONE_ACTION
    );
    marker.num_versions = 1;
    let short = lifecycle(&rule("age", "<Expiration><Days>2</Days></Expiration>"));
    assert_eq!(short.eval(&marker, now, 0).action, DELETE_VERSION_ACTION);
    assert_eq!(short.eval(&marker, utc("2026-11-22T00:00:00Z"), 0).action, NONE_ACTION);
    assert_eq!(
        lifecycle(&rule(
            "no-expiry",
            "<Transition><StorageClass>COLD</StorageClass></Transition>"
        ))
        .eval(&marker, now, 0)
        .action,
        NONE_ACTION
    );

    let mut restore = ObjectOpts {
        restore_expires: utc("2026-11-25T00:00:00Z"),
        ..object()
    };
    let no_policy = Lifecycle::default();
    assert_eq!(no_policy.eval(&restore, now, 0).action, DELETE_RESTORED_ACTION);
    restore.is_latest = false;
    assert_eq!(no_policy.eval(&restore, now, 0).action, DELETE_RESTORED_VERSION_ACTION);
    assert_eq!(no_policy.eval(&restore, restore.restore_expires, 0).action, NONE_ACTION);
    restore.is_latest = true;
    assert_eq!(short.eval(&restore, now, 0).action, DELETE_ACTION);
    assert!(DELETE_RESTORED_ACTION.delete_restored());
    assert!(DELETE_RESTORED_VERSION_ACTION.delete_versioned());
    assert!(DELETE_RESTORED_VERSION_ACTION.delete());
}

#[test]
fn noncurrent_lifecycle_uses_the_successor_time_and_retained_version_count() {
    let expire = lifecycle(&rule(
        "keep-one",
        "<NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays><NewerNoncurrentVersions>1</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
    ));
    let only_count = lifecycle(&rule(
        "keep-one",
        "<NoncurrentVersionExpiration><NewerNoncurrentVersions>1</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
    ));
    assert!(expire.has_active_rules("reports/"));
    assert!(only_count.has_active_rules("reports/"));
    let move_version = lifecycle(&rule(
        "cold-old",
        "<NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>",
    ));
    assert!(move_version.has_active_rules("reports/"));
    let mut old = ObjectOpts {
        is_latest: false,
        successor_mod_time: utc("2026-11-22T16:00:00Z"),
        ..object()
    };
    let now = utc("2026-12-02T00:00:00Z");
    assert_eq!(expire.eval(&old, now, 0).action, NONE_ACTION);
    let deletion = expire.eval(&old, now, 1);
    assert_eq!(deletion.action, DELETE_VERSION_ACTION);
    assert_eq!(deletion.due, utc("2026-11-25T00:00:00Z"));
    assert_eq!(expire.eval(&old, utc("2026-11-25T00:00:00Z"), 1).action, NONE_ACTION);
    let transition = move_version.eval(&old, now, 0);
    assert_eq!(transition.action, TRANSITION_VERSION_ACTION);
    assert_eq!(transition.due, utc("2026-11-30T00:00:00Z"));
    assert_eq!(transition.storage_class, "COLD");
    assert_eq!(
        move_version.eval(&old, utc("2026-11-29T00:00:00Z"), 0).action,
        NONE_ACTION
    );
    old.transition_status = TRANSITION_COMPLETE.into();
    assert_eq!(move_version.eval(&old, now, 0).action, NONE_ACTION);
    old.transition_status.clear();
    old.delete_marker = true;
    old.num_versions = 2;
    assert_eq!(move_version.eval(&old, now, 0).action, NONE_ACTION);
}

#[test]
fn evaluator_defers_version_deletes_for_holds_and_applicable_replication() {
    let expire = lifecycle(&rule(
        "old",
        "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration>",
    ));
    let current = ObjectOpts {
        num_versions: 3,
        ..object()
    };
    let mut held = ObjectOpts {
        is_latest: false,
        successor_mod_time: current.mod_time,
        ..current.clone()
    };
    held.user_defined
        .insert(lock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "ON".into());
    let mut pending = ObjectOpts {
        is_latest: false,
        successor_mod_time: current.mod_time,
        ..current.clone()
    };
    pending.version_purge_status = (*replication::VERSION_PURGE_PENDING).clone();
    let now = utc("2026-12-02T00:00:00Z");
    let repl = replication::Config {
        rules: vec![replication::Rule {
            status: replication::ENABLED.into(),
            filter: replication::Filter {
                prefix: "reports/".into(),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let evaluator = new_evaluator(expire.clone())
        .with_lock_retention(Some(lock::Retention {
            lock_enabled: true,
            ..Default::default()
        }))
        .with_replication_config(Some(repl));
    assert!(evaluator.is_object_locked(&held));
    assert!(!evaluator.is_object_locked(&current));
    assert!(!evaluator.is_object_locked(&ObjectOpts {
        delete_marker: true,
        ..held.clone()
    }));
    assert!(evaluator.is_pending_replication(&pending));
    assert!(!evaluator.is_pending_replication(&held));
    assert!(!evaluator.is_pending_replication(&ObjectOpts {
        name: "uploads/2026/audit.csv".into(),
        ..pending.clone()
    }));
    let events = evaluator
        .evaluate_at(&[current.clone(), held.clone(), pending.clone()], now)
        .unwrap();
    assert!(events.iter().all(|event| event.action == NONE_ACTION));
    assert!(evaluator.evaluate_at(&[], now).unwrap().is_empty());
    assert!(
        evaluator
            .evaluate_at(&[held.clone()], now)
            .unwrap_err()
            .to_string()
            .contains("number of versions mismatch")
    );
    let unlocked = new_evaluator(expire);
    assert!(!unlocked.is_object_locked(&held));
    assert!(!unlocked.is_pending_replication(&pending));
    held.version_id.clear();
    let events = unlocked.eval(&[current.clone(), held, pending], now);
    assert_eq!(events[1].action, NONE_ACTION);
    assert_eq!(events[2].action, DELETE_VERSION_ACTION);
    assert!(unlocked.evaluate(&[]).unwrap().is_empty());
}

#[test]
fn all_versions_expiration_short_circuits_unless_the_bucket_is_locked() {
    let current = ObjectOpts {
        num_versions: 2,
        ..object()
    };
    let old = ObjectOpts {
        is_latest: false,
        successor_mod_time: current.mod_time,
        ..current.clone()
    };
    let now = utc("2026-12-02T00:00:00Z");
    let policy = lifecycle(&rule(
        "all",
        "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>",
    ));
    let evaluator = new_evaluator(policy.clone());
    let pair = [current, old];
    let events = evaluator.evaluate_at(&pair, now).unwrap();
    assert_eq!(events[0].action, DELETE_ALL_VERSIONS_ACTION);
    assert_eq!(events[1].action, NONE_ACTION);
    let protected = new_evaluator(policy).with_lock_retention(Some(lock::Retention {
        lock_enabled: true,
        ..Default::default()
    }));
    let events = protected.evaluate_at(&pair, now).unwrap();
    assert!(events.iter().all(|entry| entry.action == NONE_ACTION));
}

#[test]
fn lifecycle_retention_uses_the_clock_and_fails_closed_when_time_is_unavailable() {
    let mut object = object();
    object
        .user_defined
        .insert(lock::AMZ_OBJECT_LOCK_LEGAL_HOLD.into(), "OFF".into());
    object
        .user_defined
        .insert(lock::AMZ_OBJECT_LOCK_MODE.into(), "COMPLIANCE".into());
    object.user_defined.insert(
        lock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.into(),
        "2026-12-01T12:00:00Z".into(),
    );
    let enabled = new_evaluator(Lifecycle::default()).with_lock_retention(Some(lock::Retention {
        lock_enabled: true,
        ..Default::default()
    }));
    let disabled = new_evaluator(Lifecycle::default()).with_lock_retention(Some(lock::Retention::default()));
    let now = utc("2026-11-30T12:00:00Z");
    assert!(enabled.is_object_locked_with_clock(&object, &|| Ok(now)));
    assert!(!enabled.is_object_locked_with_clock(&object, &|| Ok(utc("2026-12-01T12:00:00Z"))));
    assert!(!disabled.is_object_locked_with_clock(&object, &|| Ok(now)));
    assert!(enabled.is_object_locked_with_clock(&object, &|| Err(anyhow::anyhow!("clock unavailable"))));
    object.user_defined.remove(lock::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
    assert!(!enabled.is_object_locked_with_clock(&object, &|| Ok(now)));
}

#[test]
fn lifecycle_action_codes_keep_their_names_and_delete_classes() {
    for (action, name, deletes, version_only, all_versions) in [
        (NONE_ACTION, "NoneAction", false, false, false),
        (DELETE_ACTION, "DeleteAction", true, false, false),
        (DELETE_VERSION_ACTION, "DeleteVersionAction", true, true, false),
        (TRANSITION_ACTION, "TransitionAction", false, false, false),
        (
            TRANSITION_VERSION_ACTION,
            "TransitionVersionAction",
            false,
            false,
            false,
        ),
        (DELETE_RESTORED_ACTION, "DeleteRestoredAction", true, false, false),
        (
            DELETE_RESTORED_VERSION_ACTION,
            "DeleteRestoredVersionAction",
            true,
            true,
            false,
        ),
        (DELETE_ALL_VERSIONS_ACTION, "DeleteAllVersionsAction", true, false, true),
        (
            DEL_MARKER_DELETE_ALL_VERSIONS_ACTION,
            "DelMarkerDeleteAllVersionsAction",
            true,
            false,
            true,
        ),
        (Action(-1), "Action(-1)", false, false, false),
        (Action(10), "Action(10)", false, false, false),
    ] {
        assert_eq!(action.to_string(), name);
        assert_eq!(action.delete(), deletes, "{name}");
        assert_eq!(action.delete_versioned(), version_only, "{name}");
        assert_eq!(action.delete_all(), all_versions, "{name}");
    }
}

#[test]
fn lifecycle_distinguishes_future_expirations_and_configured_transition_dates() {
    let env = object();
    let later = lifecycle(&rule(
        "future-expiry",
        "<Expiration><Date>9999-01-01T00:00:00Z</Date></Expiration>",
    ));
    assert!(later.has_expiry());
    assert!(!later.has_active_rules("reports/"));
    let dated = lifecycle(&rule(
        "date",
        "<Transition><Date>2000-01-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>",
    ));
    assert!(dated.has_active_rules("reports/"));
    assert!(!dated.has_expiry());
    assert_eq!(dated.evaluate(&env).due, utc("2000-01-01T00:00:00Z"));
    let scheduled = lifecycle(&rule(
        "later",
        "<Transition><Date>9999-01-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>",
    ));
    assert!(scheduled.has_active_rules("reports/"));
    assert_eq!(scheduled.eval(&env, zero_time(), 0).due, utc("9999-01-01T00:00:00Z"));
    let count_only = lifecycle(&rule(
        "old",
        "<NoncurrentVersionExpiration><NewerNoncurrentVersions>3</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
    ));
    assert!(count_only.has_expiry());
    assert_eq!(expected_expiry_time(env.mod_time, -2), utc("2026-11-19T00:00:00Z"));
}
