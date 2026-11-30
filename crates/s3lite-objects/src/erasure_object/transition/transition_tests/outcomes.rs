use super::*;
use crate::restore_generation_tests::drive::MetadataDrive;
use s3lite_ports::ports::storage::{StoragePath, VersionLoc};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tier_upload_reports_a_failed_transition_when_local_metadata_loses_write_quorum() {
    let object = ObjectRef::new("reports", "report.csv");
    let drives: Vec<_> = (0..4)
        .map(|_| Arc::new(MetadataDrive::new(Err(StorageError::FileNotFound))))
        .collect();
    let set = erasure_set(
        drives
            .iter()
            .map(|drive| Some(drive.clone() as Arc<dyn StorageAPI>))
            .collect(),
    );
    let services = Arc::new(TransitionServices::default());
    install_services(&set, &services);
    let options = ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    let written = set
        .put_object(object.bucket, object.object, &mut hello_body(), options.clone())
        .await
        .unwrap();
    let mut options = ObjectOptions {
        version_id: written.version_id,
        m_time: written.mod_time,
        ..options
    };
    options.transition.e_tag = written.e_tag;
    options.transition.tier = "archive".into();
    for drive in &drives[..2] {
        drive.fail_next_write();
    }

    let error = set
        .transition_object(object.bucket, object.object, options.clone())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &ErasureError::WriteQuorum), "{error:#}");
    {
        let events = services.events.lock().unwrap();
        let [event] = events.as_slice() else {
            panic!("one failure notification")
        };
        assert_eq!(event.event_name, event::OBJECT_TRANSITION_FAILED);
        assert_eq!(event.object.version_id, options.version_id);

        let archive = services.tier.objects.lock().unwrap();
        let [stored] = archive.as_slice() else {
            panic!("one uploaded copy")
        };
        assert_eq!(stored.name, event.object.transitioned_object.name);
        assert_eq!(stored.bytes, b"hello");
    }
    for drive in &drives[..2] {
        let location = VersionLoc {
            path: StoragePath::new(object.bucket, object.object),
            version_id: options.version_id.clone(),
            ..Default::default()
        };
        let retained = drive
            .read_version(
                &Ctx::background(),
                location,
                ReadOptions {
                    read_data: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(retained.transition_status.is_empty());
        assert!(retained.inline_data());
        assert!(retained.data.is_some_and(|data| !data.is_empty()));
    }
}

#[tokio::test]
async fn a_queued_transition_preserves_a_null_delete_marker_created_since_the_scan() {
    let object = ObjectRef::new("reports", "report.csv");
    let mut marker = object_info();
    marker.version_id = NULL_VERSION_ID.into();
    marker.deleted = true;
    let set = erasure_set_with_version(&marker);
    let services = Arc::new(TransitionServices::default());
    install_services(&set, &services);
    let mut options = ObjectOptions {
        version_suspended: true,
        ..Default::default()
    };
    options.transition.tier = "archive".into();

    let latest = set
        .transition_object(object.bucket, object.object, options.clone())
        .await
        .unwrap_err();
    assert!(is_err_object_not_found(&latest), "{latest:#}");
    options.version_id = marker.version_id.clone();
    let explicit = set
        .transition_object(object.bucket, object.object, options.clone())
        .await
        .unwrap_err();
    assert!(is_err_method_not_allowed(&explicit), "{explicit:#}");

    let (retained, result) = set.get_object_info_full(object.bucket, object.object, options).await;
    assert!(is_err_method_not_allowed(&result.unwrap()));
    assert!(retained.delete_marker);
    assert_eq!(retained.version_id, marker.version_id);
    assert!(services.tier.objects.lock().unwrap().is_empty());
    assert!(services.events.lock().unwrap().is_empty());
}
