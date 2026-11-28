use super::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::parse_lifecycle_config;
use s3lite_time::Timestamp;
use std::sync::Arc;

fn listing_entry(name: &str, modified: Timestamp) -> MetaCacheEntry {
    let mut info = new_file_info(name, 2, 2);
    info.name = name.into();
    info.volume = "photos".into();
    info.erasure.index = 1;
    info.mod_time = modified;
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    MetaCacheEntry { name: name.into(), metadata: metadata.append_to(Vec::new()).unwrap(), ..Default::default() }
}

#[test]
fn listings_hide_expired_objects_only_for_the_regular_listing_api() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let xml = b"<LifecycleConfiguration><Rule><ID>expire-archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Expiration><Days>14</Days></Expiration></Rule></LifecycleConfiguration>";
    let lifecycle = Arc::new(parse_lifecycle_config(xml.as_slice()).unwrap());
    let mut options = ListPathOptions { bucket: "photos".into(), lifecycle: Some(lifecycle), ..Default::default() };
    let old_date = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let mut old_archive = listing_entry("archive/scan.png", old_date);
    let mut recent_archive = listing_entry("archive/upload.png", Timestamp::now());
    let mut old_outside_archive = listing_entry("inbox/scan.png", old_date);

    assert!(trigger_expiry_and_repl(app, &ctx, &options, &mut old_archive));
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut recent_archive));
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut old_outside_archive));
    options.versioned = true;
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut old_archive));
    options.versioned = false;
    options.v1 = true;
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut old_archive));
}

#[test]
fn a_prefix_has_no_object_to_expire_and_an_unconfigured_bucket_keeps_old_objects() {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let options = ListPathOptions { bucket: "photos".into(), ..Default::default() };
    let mut prefix = MetaCacheEntry { name: "archive/".into(), ..Default::default() };
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut prefix));
    let mut archived = listing_entry("archive/scan.png", Timestamp::from_unix(1_700_000_000, 0).unwrap());
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut archived));
}

#[test]
fn a_versioned_listing_queues_a_real_expiry_task_and_skips_damaged_metadata() {
    use crate::object_layer_tests::ListingObjects;
    use s3lite_bucket_rules::internal::bucket::versioning;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

    let ctx = Ctx::background();
    let app = Box::leak(Box::new(AppState::new()));
    let (send, mut receive) = tokio::sync::mpsc::channel(4);
    let expiry = Arc::new(ExpiryState {
        mu: Default::default(), workers: Some(Arc::new(vec![send])).into(), ctx: ctx.clone(),
        obj_api: Arc::new(ListingObjects(SysDirs::standard())), stats: Default::default(), app,
    });
    app.ilm.set_expiry_state(expiry.clone());

    let xml = b"<LifecycleConfiguration><Rule><ID>expire-archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>";
    let lifecycle = Arc::new(parse_lifecycle_config(xml.as_slice()).unwrap());
    let mut options = ListPathOptions { bucket: "photos".into(), versioned: true, lifecycle: Some(lifecycle),
        versioning: Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }), ..Default::default() };
    let mut old = listing_entry("archive/scan.png", Timestamp::from_unix(1_700_000_000, 0).unwrap());
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut old));
    let message = receive.try_recv().unwrap().unwrap();
    let task = message.as_any().downcast_ref::<ExpiryTask>().unwrap();
    assert_eq!((&*task.obj_info.bucket, &*task.obj_info.name), ("photos", "archive/scan.png"));
    assert!(task.event.action.delete());
    assert_eq!(expiry.pending_tasks(), 0);

    // A listing can encounter a partially written metadata record left after a failed drive write.
    let mut damaged = listing_entry("archive/partial.png", Timestamp::from_unix(1_700_000_000, 0).unwrap());
    damaged.metadata.truncate(9);
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut damaged));
    options.versioned = false;
    assert!(!trigger_expiry_and_repl(app, &ctx, &options, &mut damaged));
    assert!(receive.try_recv().is_err());
}
