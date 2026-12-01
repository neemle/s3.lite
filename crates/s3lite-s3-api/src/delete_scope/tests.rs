use super::*;
use crate::doubles_tests::{ScriptedObjects, request};
use http::{HeaderMap, Method};
use s3lite_services::cmd::new_obj_sweeper;
use s3lite_services::internal::http as xhttp;
use s3lite_types::cmd::{InsufficientReadQuorum, ObjectLocked, ObjectNotFound};
use std::collections::HashMap;
use std::sync::Mutex;

const BUCKET: &str = "records";
const KEY: &str = "archive";
const VERSION: &str = "2bcbecb7-b4ca-4df3-adbf-a268db2311b8";

fn scope() -> Scope {
    let (request, _) = request(
        "DeleteObject",
        (BUCKET, KEY),
        Method::DELETE,
        "/records/archive",
        HeaderMap::new(),
        (),
        ScriptedObjects::default(),
    );
    Scope::new(&Cx::of(&request), BUCKET, KEY)
}

fn protected_version() -> ObjectInfo {
    ObjectInfo {
        version_id: VERSION.into(),
        user_defined: HashMap::from([
            (xhttp::AMZ_OBJECT_LOCK_MODE.into(), "COMPLIANCE".into()),
            (
                xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.into(),
                "2099-02-01T00:00:00Z".into(),
            ),
        ]),
        ..Default::default()
    }
}

#[tokio::test]
async fn deleting_an_explicit_version_checks_retention_while_adding_a_marker_can_leave_it_protected() {
    let scope = scope();
    let mut marker = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    scope.guard_retention(&mut marker, "", true);
    assert!(!marker.refuse_locked_overwrite);
    marker.eval_retention_bypass_fn.unwrap()(protected_version(), None)
        .await
        .unwrap();

    let mut explicit = ObjectOptions {
        versioned: true,
        version_id: VERSION.into(),
        ..Default::default()
    };
    scope.guard_retention(&mut explicit, VERSION, true);
    let check = explicit.eval_retention_bypass_fn.unwrap();
    let refusal = check(protected_version(), None).await.unwrap_err();
    assert!(refusal.downcast_ref::<ObjectLocked>().is_some());

    let missing = ObjectNotFound {
        bucket: BUCKET.into(),
        object: KEY.into(),
        ..Default::default()
    };
    check(ObjectInfo::default(), Some(missing.into())).await.unwrap();
    let quorum = InsufficientReadQuorum {
        bucket: BUCKET.into(),
        object: KEY.into(),
        ..Default::default()
    };
    let error = check(ObjectInfo::default(), Some(quorum.into())).await.unwrap_err();
    assert!(error.downcast_ref::<InsufficientReadQuorum>().is_some());
}

#[tokio::test]
async fn a_locked_bucket_without_versioning_protects_the_null_version_in_single_and_batch_deletes() {
    let scope = scope();
    let mut options = ObjectOptions::default();
    scope.guard_retention(&mut options, "", true);
    assert!(options.refuse_locked_overwrite);
    let single = options.eval_retention_bypass_fn.unwrap();
    let batch = scope.bypass_fn(&target(KEY, ""));
    let null_version = ObjectInfo {
        version_id: NULL_VERSION_ID.into(),
        ..protected_version()
    };

    for check in [single, batch] {
        let refusal = check(null_version.clone(), None).await.unwrap_err();
        assert!(refusal.downcast_ref::<ObjectLocked>().is_some());
        check(ObjectInfo::default(), None).await.unwrap();
    }
}

#[tokio::test]
async fn a_marker_or_an_unreadable_unlocked_object_does_not_add_a_retention_refusal() {
    let scope = scope();
    let mut marker = ObjectOptions { delete_marker: true, ..Default::default() };
    scope.guard_retention(&mut marker, "", true);
    let check_marker = marker.eval_retention_bypass_fn.unwrap();
    assert!(!marker.refuse_locked_overwrite);

    check_marker(protected_version(), None).await.unwrap();

    let mut unlocked = ObjectOptions::default();
    scope.guard_retention(&mut unlocked, "", false);
    let check_unlocked = unlocked.eval_retention_bypass_fn.unwrap();
    let unreadable = InsufficientReadQuorum {
        bucket: BUCKET.into(), object: KEY.into(), ..Default::default()
    };

    check_unlocked(ObjectInfo::default(), Some(unreadable.into())).await.unwrap();
}

#[tokio::test]
async fn single_and_batch_deletes_save_the_remote_tier_location_for_a_local_version() {
    let scope = scope();
    let options = ObjectOptions::default();
    let sweeper = Arc::new(Mutex::new(new_obj_sweeper(BUCKET, KEY)));
    let local = scope.metadata_fn(&options, false, sweeper.clone());
    let replica = scope.metadata_fn(&options, true, sweeper.clone());
    let slots = Arc::new(Mutex::new(vec![Some(new_obj_sweeper(BUCKET, KEY))]));
    let object = target(KEY, VERSION);
    let batch = scope.batch_metadata_fn(&object, &options, (false, slots.clone(), 0));
    let mut stored = ObjectInfo {
        version_id: VERSION.into(),
        ..Default::default()
    };
    stored.transitioned_object.tier = "COLD".into();
    stored.transitioned_object.name = "remote-archive".into();

    let (_, decision, error) = replica(stored.clone(), None).await;
    assert!(!decision.replicate_any());
    assert!(error.is_none());
    assert!(sweeper.lock().unwrap().remote_object.is_empty());

    for evaluate in [&local, &batch] {
        let (info, decision, error) = evaluate(stored.clone(), None).await;
        assert_eq!(info.version_id, VERSION);
        assert!(!decision.replicate_any());
        assert!(error.is_none());
    }
    assert_eq!(sweeper.lock().unwrap().remote_object, "remote-archive");
    assert_eq!(
        slots.lock().unwrap()[0].as_ref().unwrap().remote_object,
        "remote-archive"
    );

    for evaluate in [&local, &batch] {
        let unavailable = InsufficientReadQuorum { bucket: BUCKET.into(), object: KEY.into(), ..Default::default() };
        let (_, decision, failure) = evaluate(ObjectInfo::default(), Some(unavailable.into())).await;
        assert!(!decision.replicate_any());
        assert!(failure.is_none());
    }
    assert_eq!(sweeper.lock().unwrap().remote_object, "remote-archive");
    assert_eq!(slots.lock().unwrap()[0].as_ref().unwrap().remote_object, "remote-archive");
}
