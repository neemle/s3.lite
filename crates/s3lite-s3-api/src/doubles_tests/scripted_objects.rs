use super::*;

/// Configures an archive tier and captures cleanup jobs before an expiry worker would run them.
pub(crate) fn archive_cleanup_queue(
    state: &'static AppState,
    objects: Arc<ScriptedObjects>,
) -> tokio::sync::mpsc::Receiver<ExpiryOpMsg> {
    let tiers = new_tier_config_mgr(&state.repl, state.host_ports());
    tiers.tiers.write().insert("COLD".into(), admin_types::TierConfig {
        name: "COLD".into(),
        type_: admin_types::S3,
        version: admin_types::TIER_CONFIG_VER.into(),
        s3: Some(admin_types::TierS3 {
            endpoint: "https://archive.example".into(),
            bucket: "archive".into(),
            ..Default::default()
        }),
        ..Default::default()
    });
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(tiers)));
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    state.ilm.set_expiry_state(Arc::new(ExpiryState {
        mu: parking_lot::RwLock::new(()),
        workers: parking_lot::RwLock::new(Some(Arc::new(vec![sender]))),
        ctx: Ctx::background(),
        obj_api: objects,
        stats: ExpiryStats::default(),
        app: state,
    }));
    receiver
}

/// An object layer that answers from the script below and records every call it received, in order.
///
/// A method that is not scripted answers with an error naming itself, so a test that reaches it learns at once which
/// part of the script it has to fill in; nothing here ever blocks or waits.
pub(crate) struct ScriptedObjects {
    pub(crate) calls: Mutex<Vec<String>>,
    pub(crate) locker: Arc<ScriptLocker>,
    pub(crate) lock_objects_error: Mutex<Option<Error>>,
    /// The answer of `get_bucket_info`; `None` means the bucket is not there.
    pub(crate) bucket: Option<BucketInfo>,
    pub(crate) bucket_info_error: Mutex<Option<Error>>,
    pub(crate) made_buckets: Mutex<Vec<(String, MakeBucketOptions)>>,
    pub(crate) make_bucket_error: Mutex<Option<Error>>,
    pub(crate) deleted_buckets: Mutex<Vec<(String, DeleteBucketOptions)>>,
    pub(crate) bucket_not_empty: bool,
    /// The answer of `get_object_info`; `None` means the object is not there.
    pub(crate) object: Option<ObjectInfo>,
    pub(crate) object_info_error: Mutex<Option<Error>>,
    pub(crate) object_metadata_error: Mutex<Option<Error>>,
    pub(crate) object_info_versions: Mutex<Vec<String>>,
    pub(crate) object_read_error: Mutex<Option<Error>>,
    pub(crate) delete_replication: Mutex<Vec<s3lite_services::cmd::ReplicateDecision>>,
    /// A state change that happens while a GET or HEAD waits for the object layer.
    pub(crate) during_lookup: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// A read that fails after the metadata and its preconditions have been checked.
    pub(crate) open_after_info_error: Mutex<Option<Error>>,
    /// A single persisted object served by `get_object_n_info`.
    pub(crate) stored_object: Option<StoredObject>,
    pub(crate) skip_read_precondition: std::sync::atomic::AtomicBool,
    pub(crate) read_error_after: Option<usize>,
    pub(crate) read_closed: Arc<tokio::sync::Notify>,
    /// The answer of `list_buckets`.
    pub(crate) buckets: Vec<BucketInfo>,
    /// The answer of `list_objects`.
    pub(crate) listing: ListObjectsInfo,
    /// When set, the listing methods refuse with this message instead of answering their page.
    pub(crate) listing_fail: Option<String>,
    /// The answer of `list_objects_v2`.
    pub(crate) listing_v2: ListObjectsV2Info,
    /// The answer of `list_object_versions`.
    pub(crate) versions: ListObjectVersionsInfo,
    /// The answer of `list_multipart_uploads`.
    pub(crate) uploads: ListMultipartsInfo,
    /// The answer of `list_object_parts`.
    pub(crate) parts: ListPartsInfo,
    /// The answer of `get_multipart_info`.
    pub(crate) upload: MultipartInfo,
    pub(crate) multipart_info_error: Mutex<Option<Error>>,
    /// The answer of `new_multipart_upload`.
    pub(crate) new_upload: NewMultipartUploadResult,
    pub(crate) new_upload_options: Mutex<Vec<ObjectOptions>>,
    pub(crate) abort_error: Mutex<Option<Error>>,
    pub(crate) complete_error: Mutex<Option<Error>>,
    pub(crate) complete_gate: Option<Arc<tokio::sync::Notify>>,
    /// The answer of `put_object_part` and `copy_object_part`.
    pub(crate) part: PartInfo,
    /// The answer of every method that stores something (put, copy, delete, complete, tags, metadata).
    pub(crate) written: ObjectInfo,
    pub(crate) put_writes: Mutex<Vec<StoredUpload>>,
    pub(crate) part_writes: Mutex<Vec<StoredUpload>>,
    pub(crate) copied_parts: Mutex<Vec<(i64, i64, StoredUpload)>>,
    pub(crate) copy_plan: Mutex<Option<Result<CopyObjectPlan>>>,
    pub(crate) copy_writes: Mutex<Vec<StoredCopy>>,
    pub(crate) updated_object_metadata: Mutex<Vec<ObjectInfo>>,
    /// The answer of `get_object_tags`.
    pub(crate) object_tags: Option<tags::Tags>,
    pub(crate) tag_read_error: Mutex<Option<Error>>,
    pub(crate) tag_write_error: Mutex<Option<Error>>,
    pub(crate) tag_options: Mutex<Vec<ObjectOptions>>,
    pub(crate) restore_registration: Mutex<Option<Result<RestoreRequestStatus>>>,
    pub(crate) restore_failure: Mutex<Option<Error>>,
    pub(crate) restore_options: Mutex<Vec<ObjectOptions>>,
    /// The answer of `health`.
    pub(crate) health: HealthResult,
    /// The answer of `storage_info` and `local_storage_info`.
    pub(crate) storage: StorageInfo,
    /// The answer of `backend_info`.
    pub(crate) backend: admin_types::BackendInfo,
    /// The answer of `set_drive_counts`.
    pub(crate) drive_counts: Vec<i32>,
    /// The answer of `delete_objects`.
    pub(crate) deleted: Vec<DeletedObject>,
    pub(crate) delete_error: Mutex<Option<Error>>,
    pub(crate) delete_errors: Mutex<Vec<Option<Error>>>,
    pub(crate) single_deletes: Mutex<Vec<ObjectOptions>>,
    pub(crate) bulk_deletes: Mutex<Vec<Vec<ObjectToDelete>>>,
    pub(crate) bulk_delete_options: Mutex<Vec<ObjectOptions>>,
}

impl Default for ScriptedObjects {
    fn default() -> Self {
        ScriptedObjects {
            calls: Mutex::new(Vec::new()),
            locker: Arc::new(ScriptLocker::default()),
            lock_objects_error: Mutex::new(None),
            bucket: None,
            bucket_info_error: Mutex::new(None),
            made_buckets: Mutex::new(Vec::new()),
            make_bucket_error: Mutex::new(None),
            deleted_buckets: Mutex::new(Vec::new()),
            bucket_not_empty: false,
            object: None,
            object_info_error: Mutex::new(None),
            object_metadata_error: Mutex::new(None),
            object_info_versions: Mutex::new(Vec::new()),
            object_read_error: Mutex::new(None),
            delete_replication: Mutex::new(Vec::new()),
            during_lookup: Mutex::new(None),
            open_after_info_error: Mutex::new(None),
            stored_object: None,
            skip_read_precondition: false.into(),
            read_error_after: None,
            read_closed: Arc::new(tokio::sync::Notify::new()),
            buckets: Vec::new(),
            listing: ListObjectsInfo::default(),
            listing_fail: None,
            listing_v2: ListObjectsV2Info::default(),
            versions: ListObjectVersionsInfo::default(),
            uploads: ListMultipartsInfo::default(),
            parts: ListPartsInfo::default(),
            upload: MultipartInfo::default(),
            multipart_info_error: Mutex::new(None),
            new_upload: NewMultipartUploadResult::default(),
            new_upload_options: Mutex::new(Vec::new()),
            abort_error: Mutex::new(None),
            complete_error: Mutex::new(None),
            complete_gate: None,
            part: PartInfo::default(),
            written: ObjectInfo::default(),
            put_writes: Mutex::new(Vec::new()),
            part_writes: Mutex::new(Vec::new()),
            copied_parts: Mutex::new(Vec::new()),
            copy_plan: Mutex::new(None),
            copy_writes: Mutex::new(Vec::new()),
            updated_object_metadata: Mutex::new(Vec::new()),
            object_tags: None,
            tag_read_error: Mutex::new(None),
            tag_write_error: Mutex::new(None),
            tag_options: Mutex::new(Vec::new()),
            restore_registration: Mutex::new(None),
            restore_failure: Mutex::new(None),
            restore_options: Mutex::new(Vec::new()),
            health: HealthResult::default(),
            storage: StorageInfo::default(),
            backend: admin_types::BackendInfo::default(),
            drive_counts: Vec::new(),
            deleted: Vec::new(),
            delete_error: Mutex::new(None),
            delete_errors: Mutex::new(Vec::new()),
            single_deletes: Mutex::new(Vec::new()),
            bulk_deletes: Mutex::new(Vec::new()),
            bulk_delete_options: Mutex::new(Vec::new()),
        }
    }
}

impl ScriptedObjects {
    pub(super) async fn check_write_condition(&self, object: ObjectRef<'_>, options: &ObjectOptions) -> Result<()> {
        if let Some(check) = &options.check_precond_fn {
            match self.object.as_ref().filter(|info| !info.delete_marker) {
                Some(current) if check(current.clone()).await => return Err(PreConditionFailed {}.into()),
                None if options.has_if_match => {
                    return Err(ObjectNotFound {
                        bucket: object.bucket.into(),
                        object: object.object.into(),
                        ..Default::default()
                    }.into());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// The names the layer was asked, in order, for the assertions of a test.
    pub(crate) fn asked(&self) -> Vec<String> {
        self.calls.lock().clone()
    }

    /// The error of a method the test did not script: it names the method, so the reason a handler stopped is readable.
    pub(super) fn not_scripted(&self, method: &str) -> Error {
        self.calls.lock().push(format!("unscripted {method}"));
        anyhow!("not scripted: {method}")
    }
}
