use super::object_upload::hello_body;
use super::*;
use s3lite_types::reloc::usage::{ObjectToDelete, ObjectV};
use std::sync::Mutex;

fn request(object: &str, version_id: &str) -> ObjectToDelete {
    ObjectToDelete {
        object_v: ObjectV {
            object_name: object.into(),
            version_id: version_id.into(),
        },
        ..Default::default()
    }
}

#[tokio::test]
async fn bulk_delete_obeys_the_bucket_versioning_rule_for_each_prefix() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    lifecycle_policy::install(&set, None);
    for key in ["history/report.csv", "incoming/report.csv"] {
        set.put_object("reports", key, &mut hello_body(), ObjectOptions::default())
            .await
            .unwrap();
    }
    let objects = vec![request("history/report.csv", ""), request("incoming/report.csv", "")];
    let options = ObjectOptions {
        versioned: true,
        prefix_enabled_fn: Some(Arc::new(|key| key.starts_with("history/"))),
        ..Default::default()
    };

    let (deleted, errors) = set.delete_objects("reports", &objects, options).await;
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    assert!(deleted[0].delete_marker && deleted[0].found);
    assert!(!deleted[1].delete_marker && deleted[1].found);
    assert_ne!(deleted[0].delete_marker_version_id, NULL_VERSION_ID);

    let (marker, error) = set
        .get_object_info_full("reports", "history/report.csv", ObjectOptions::default())
        .await;
    assert!(is_err_object_not_found(&error.unwrap()));
    assert_eq!(marker.version_id, deleted[0].delete_marker_version_id);
    let old = set
        .get_object_info(
            "reports",
            "history/report.csv",
            ObjectOptions {
                versioned: true,
                version_id: NULL_VERSION_ID.into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(old.size, 5);
    let error = set
        .get_object_info("reports", "incoming/report.csv", ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error), "{error:#}");
}

#[tokio::test]
async fn bulk_delete_reports_quorum_loss_and_retries_after_the_drive_recovers() {
    let info = object_info();
    let failing = drive_with(info.clone(), 2);
    let set = erasure_set(vec![
        Some(drive_with(info.clone(), 0)),
        Some(drive_with(info.clone(), 1)),
        Some(failing.clone()),
        None,
    ]);
    let repairs = Arc::new(Mutex::new(Vec::new()));
    set.deps.heal.mrf_partial_op_hook.store(Some(Arc::new(Box::new({
        let repairs = repairs.clone();
        move |repair| repairs.lock().unwrap().push(repair)
    }))));
    let objects = vec![request("report.csv", &info.version_id)];
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };

    failing.fail_next_write();
    let (deleted, errors) = set.delete_objects("reports", &objects, options.clone()).await;
    assert!(is_err_write_quorum(errors[0].as_ref().unwrap()), "{errors:?}");
    assert!(!deleted[0].found);
    {
        let repairs = repairs.lock().unwrap();
        let [repair] = repairs.as_slice() else {
            panic!("one failed deletion queued for repair")
        };
        assert_eq!(repair.object, "report.csv");
        assert_eq!(repair.version_id, info.version_id);
    }

    let (deleted, errors) = set.delete_objects("reports", &objects, options).await;
    assert!(errors[0].is_none(), "{errors:?}");
    assert!(deleted[0].found);
    assert_eq!(deleted[0].version_id, info.version_id);
}

#[tokio::test]
async fn a_bulk_delete_that_keeps_the_audit_log_quiet_removes_the_same_versions() {
    let info = object_info();
    let set = erasure_set_with_version(&info);
    let objects = vec![request("report.csv", &info.version_id)];

    let (deleted, errors) = set
        .delete_objects("reports", &objects, ObjectOptions { versioned: true, no_audit_log: true, ..Default::default() })
        .await;
    assert!(errors.iter().all(Option::is_none), "{errors:?}");
    assert!(deleted[0].found);
    let error = set
        .get_object_info("reports", "report.csv", ObjectOptions::default())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&error), "the version is gone: {error:#}");
}

#[tokio::test]
async fn a_bulk_delete_reports_the_marker_it_could_not_write_but_stays_quiet_about_an_absent_version() {
    let info = object_info();
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let objects = vec![request("report.csv", &info.version_id), request("report.csv", "")];

    let (deleted, errors) = set
        .delete_objects("reports", &objects, ObjectOptions { versioned: true, ..Default::default() })
        .await;

    assert!(errors[0].is_none(), "a version no drive holds is simply gone: {:?}", errors[0]);
    assert!(!deleted[0].found, "nothing was removed for that version");
    assert!(deleted[1].delete_marker, "the entry without a version id writes a marker");
    assert!(errors[1].is_some(), "no drive could take the marker: {:?}", errors[1]);
}
