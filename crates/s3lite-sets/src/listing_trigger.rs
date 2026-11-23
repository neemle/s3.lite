//! The expiry and replication triggers of a listing (they reach the ILM and scanner crates, which sit below this one).
#![warn(unused_must_use)]
use s3lite_service_core::cmd::HostDecrypter;
use s3lite_bucket_rules::domain::bucket_rules::versioning;
use s3lite_ilm::ilm_ports::IlmSlots;
use s3lite_ilm::lifecycle_actions::eval_action_from_lifecycle;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_metacache::cmd::metacache_set::ListPathOptions;
use s3lite_ports::hubs::iam::lifecycle;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{AppState, BucketConfigUpdates, cfg, ilm};
use s3lite_service_core::cmd::hub_ports::{
    HostPorts, RemoteTargetAdministration, ReplicationStatsUpdates, enqueue_replication_heal,
};
use s3lite_service_core::internal::event;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_S3_LIST_OBJECTS;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use s3lite_ctx::Ctx;

// triggerExpiryAndRepl applies lifecycle and replication actions on the listing
// It returns true if the listing is non-versioned and the given object is expired.
pub fn trigger_expiry_and_repl(app: &'static AppState, ctx: &Ctx, options: &ListPathOptions, entry: &mut MetaCacheEntry) -> bool {
    let versioned = options.versioning.as_ref().is_some_and(|versioning| versioning.versioned(&entry.name));
    let Some(skip) = latest_is_expired(app.host_ports(), ctx, options, entry, versioned) else { return false };

    let Ok(file_versions) = entry.file_info_versions(&options.bucket) else { return skip };

    // Expire all versions if needed, if not attempt to queue for replication.
    for version in file_versions.versions.iter() {
        let object_info = version.to_object_info(&HostDecrypter(app.host_ports()), &options.bucket, &entry.name, versioned);

        if queue_expiry(&app.ilm, ctx, options, &object_info) {
            continue;
        } // queue version for replication upon expired restored copies if needed.

        trigger_block_on(enqueue_replication_heal(app, ctx, object_info, options.replication.clone(), 0));
    }
    skip
}

// Whether the lifecycle rules delete the latest version of a listed entry (a restored copy aside): such an entry is
// left out of a regular, unversioned listing. None when the entry cannot be decoded, which ends the whole trigger.
fn latest_is_expired(cfg: HostPorts<'_>, ctx: &Ctx, options: &ListPathOptions, entry: &mut MetaCacheEntry, versioned: bool) -> Option<bool> {
    // skip latest object from listing only for regular
    // listObjects calls, versioned based listing cannot
    // filter out between versions 'obj' cannot be truncated
    // in such a manner, so look for skipping an object only
    // for regular ListObjects() call only.
    if options.versioned || options.v1 {
        return Some(false);
    }
    let file_info = entry.file_info(&options.bucket).ok()?;
    let object_info = file_info.to_object_info(&HostDecrypter(cfg), &options.bucket, &entry.name, versioned);
    let Some(lifecycle) = &options.lifecycle else { return Some(false) };
    let action = trigger_block_on(eval_action_from_lifecycle(ctx, (**lifecycle).clone(), options.retention.clone(), options.replication.config.as_ref(), object_info)).action;
    Some(action.delete() && !action.delete_restored())
}

// Queues a version the lifecycle rules delete for expiry; true when it must not be queued for replication (a
// restored copy still is).
fn queue_expiry(ilm: &'static IlmState, ctx: &Ctx, options: &ListPathOptions, object_info: &ObjectInfo) -> bool {
    let Some(lifecycle) = &options.lifecycle else { return false };
    let event = trigger_block_on(eval_action_from_lifecycle(ctx, (**lifecycle).clone(), options.retention.clone(), options.replication.config.as_ref(), object_info.clone()));
    if !event.action.delete() {
        return false;
    }
    if let Some(expiry) = ilm.expiry_state_now() {
        expiry.enqueue_by_days(object_info.clone(), event.clone(), LC_EVENT_SRC_S3_LIST_OBJECTS);
    }
    !event.action.delete_restored()
}

// triggerBlockOn drives an async call from the sync listing filter (the caller is a sync closure).
fn trigger_block_on<F: std::future::Future>(future: F) -> F::Output {
    s3lite_rt::block_on(future)
}
