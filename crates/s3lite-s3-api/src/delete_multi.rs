//! DeleteObjects, like the old `DeleteMultipleObjectsHandler`: the request is checked, every object is authorized and
//! prepared on its own (version id, directory objects, replication decision, tier sweeper), duplicates are folded, the
//! objects go to the object layer (the ones that need their own lock one by one, the rest in bulk) and the answer lists
//! what was deleted and what failed, one entry per object of the request. This module plans; `delete_multi_run`
//! executes and `delete_multi_reply` answers.
use crate::convert::non_empty;
use crate::ctx::Cx;
use crate::delete::target;
use crate::delete_multi_reply::answer;
use crate::delete_multi_run::{Rules, Sweepers};
use s3lite_services::cmd::{
    authorize_request_with, check_bucket_delete_metadata, delete_object_action, ErrorCodeMapExt, go_uuid_parse_err, has_replication_rules, new_obj_sweeper,
    trim_leading_slash, update_req_context, validate_length_and_checksum, AuthCtx, DeletedObject, ObjectToDelete, ObjectV,
};
use s3lite_services::internal::bucket::replication;
use s3lite_services::internal::logger;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{
    ERROR_CODES, APIError, ERR_ENTITY_TOO_LARGE, ERR_MALFORMED_XML, ERR_MISSING_CONTENT_LENGTH, ERR_MISSING_CONTENT_MD5, ERR_NO_SUCH_VERSION, ERR_NONE,
};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use s3s::dto::{Delete, DeleteObjectsInput, DeleteObjectsOutput};
use s3s::{S3Request, S3Response, S3Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What the S3 API allows in one request.
const MAX_OBJECTS: usize = 1000;
/// The longest body the old handler read: 100000 names of at most 1024 bytes, twice for the XML around them.
const MAX_BODY: i64 = 2 * 100_000 * 1024;

/// What became of one object of the request.
#[derive(Clone)]
pub(crate) enum Slot {
    Done(DeletedObject),
    Failed(s3s::dto::Error),
}

impl Default for Slot {
    fn default() -> Slot {
        Slot::Done(DeletedObject::default())
    }
}

pub(crate) struct Batch {
    pub cx: Cx,
    pub bucket: String,
    pub quiet: bool,
    pub requested: Vec<ObjectToDelete>,
    pub slots: Vec<Slot>,
    /// The distinct objects to delete with the index of the request entry that named them first.
    pub queue: Vec<(ObjectToDelete, usize)>,
    positions: HashMap<ObjectToDelete, usize>,
    /// A request entry that repeats an earlier one answers like it.
    pub duplicates: HashMap<usize, usize>,
    pub rules: Rules,
    pub sweepers: Sweepers,
}

pub(crate) async fn delete_objects(request: S3Request<DeleteObjectsInput>) -> S3Result<S3Response<DeleteObjectsOutput>> {
    let i = &request.input;
    let mut context = Cx::of("DeleteMultipleObjects", &request, &i.bucket, "")?;
    precheck(&context)?;
    let requested = requested(&i.delete);
    let names: Vec<ObjectV> = requested.iter().map(|identifier| identifier.object_v.clone()).collect();
    context.ctx = update_req_context(&context.ctx, &names);
    // Return Malformed XML as S3 spec if the number of objects is empty.
    if requested.is_empty() || requested.len() > MAX_OBJECTS {
        return Err(context.deny(ERR_MALFORMED_XML));
    }
    let mut batch = Batch::open(context, &i.bucket, requested, i.delete.quiet == Some(true)).await?;
    batch.plan().await;
    batch.execute().await?;
    Ok(answer(&batch).await)
}

/// A checksum of the body is required, and so is its length.
fn precheck(context: &Cx) -> S3Result<()> {
    require_checksum(context)?;
    if context.head.content_length <= 0 {
        return Err(context.deny(ERR_MISSING_CONTENT_LENGTH));
    }
    if context.head.content_length > MAX_BODY {
        return Err(context.deny(ERR_ENTITY_TOO_LARGE));
    }
    Ok(())
}

/// The body of the request must come with a Content-MD5 or a checksum header.
pub(crate) fn require_checksum(context: &Cx) -> S3Result<()> {
    if validate_length_and_checksum(&mut context.head.clone()) { Ok(()) } else { Err(context.deny(ERR_MISSING_CONTENT_MD5)) }
}

/// The objects of the request; a name that starts with a slash is the name without it.
fn requested(delete: &Delete) -> Vec<ObjectToDelete> {
    let named = |identifier: &s3s::dto::ObjectIdentifier| target(&trim_leading_slash(&identifier.key), identifier.version_id.as_deref().unwrap_or(""));
    delete.objects.iter().map(named).collect()
}

/// The error entry of an object that was not deleted (`message` replaces the one of the table).
pub(crate) fn failure(api: &APIError, object: &ObjectToDelete, message: Option<String>) -> s3s::dto::Error {
    s3s::dto::Error {
        code: Some(api.code.clone()),
        message: Some(message.unwrap_or_else(|| api.description.clone())),
        key: non_empty(&object.object_name),
        version_id: non_empty(&object.version_id),
    }
}

impl Batch {
    async fn open(context: Cx, bucket: &str, requested: Vec<ObjectToDelete>, quiet: bool) -> S3Result<Batch> {
        let replicate = has_replication_rules(&context.state.buckets, &context.ctx, bucket, &requested).await;
        let (versioning, locks) = check_bucket_delete_metadata(&context.state.buckets, bucket).await.map_err(|error| context.fail(&error))?;
        let tiered = !context.state.tiers.tier_config_mgr.empty();
        let rules = Rules { versioning: versioning.unwrap_or_default(), locked: locks.lock_enabled, replicate, tiered };
        let count = requested.len();
        let sweepers: Sweepers = Arc::new(Mutex::new((0..count).map(|_| None).collect()));
        Ok(Batch {
            cx: context,
            bucket: bucket.to_string(),
            quiet,
            requested,
            slots: vec![Slot::default(); count],
            queue: Vec::new(),
            positions: HashMap::new(),
            duplicates: HashMap::new(),
            rules,
            sweepers,
        })
    }

    /// Every object is authorized, checked and prepared; what fails is answered with its error, the rest is queued.
    async fn plan(&mut self) {
        for index in 0..self.requested.len() {
            let object = self.requested[index].clone();
            match self.prepare(index, object).await {
                Ok(object) => self.enqueue(object, index),
                Err(failed) => self.slots[index] = Slot::Failed(failed),
            }
        }
    }

    async fn prepare(&self, index: usize, mut object: ObjectToDelete) -> Result<ObjectToDelete, s3s::dto::Error> {
        self.authorize(&object).await?;
        check_version(&object)?;
        // All deletes on directory objects need to be for the null version; decided before the lookup so the retention check
        // reads the version the delete removes.
        if s3lite_kernel::domain::kernel::objnames::is_dir_object(&object.object_name) && object.version_id.is_empty() {
            object.version_id = NULL_VERSION_ID.to_string();
        }
        // Every physical version delete checks the version's own protection under its mutation lock.
        if object.version_id.is_empty() && !self.rules.locked_null(&object) {
            self.inspect(index, &mut object).await;
        }
        Ok(object)
    }

    async fn authorize(&self, object: &ObjectToDelete) -> Result<(), s3s::dto::Error> {
        if let Some(info) = logger::get_req_info(&self.cx.ctx) {
            info.set_object_name(object.object_name.clone());
            info.set_version_id(object.version_id.clone());
        }
        let action = delete_object_action(&object.version_id);
        match authorize_request_with(&AuthCtx::of(self.cx.state), &self.cx.ctx, &self.cx.head, action).await {
            ERR_NONE => Ok(()),
            code => Err(failure(&ERROR_CODES.to_api_err(code), object, None)),
        }
    }

    /// The stored version, read when the replication rules or the tier sweeper need it: the sweeper of the object and the
    /// replication decision that goes with the delete.
    async fn inspect(&self, index: usize, object: &mut ObjectToDelete) {
        if !self.rules.replicate && !self.rules.tiered {
            return;
        }
        let mut opts = self.rules.options(object);
        if self.rules.tiered && object.version_id.is_empty() && opts.version_suspended {
            opts.version_id = NULL_VERSION_ID.to_string();
        }
        let (context, name) = (&self.cx, &object.object_name);
        let (stored, gerr) = match context.objects.get_object_info(&context.ctx, &self.bucket, name, opts.clone()).await {
            Ok(oi) => (oi, None),
            Err(error) => (ObjectInfo::default(), Some(error)),
        };
        if self.rules.tiered {
            self.track_tier(index, object, &opts, &stored);
        }
        if self.rules.replicate {
            self.mark_replication(object, &opts, (&stored, gerr.as_ref())).await;
        }
    }

    fn track_tier(&self, index: usize, object: &ObjectToDelete, options: &s3lite_ports::cmd::object_api_interface::ObjectOptions, stored: &ObjectInfo) {
        let mut sweeper = new_obj_sweeper(&self.bucket, &object.object_name);
        sweeper.with_version(&options.version_id).with_versioning(options.versioned, options.version_suspended);
        sweeper.set_transition_state(stored.transitioned_object.clone());
        self.sweepers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index] = Some(sweeper);
    }

    /// What the replication rules decide for the delete is carried by the object into the object layer.
    async fn mark_replication(
        &self,
        object: &mut ObjectToDelete,
        options: &s3lite_ports::cmd::object_api_interface::ObjectOptions,
        stored: (&ObjectInfo, Option<&anyhow::Error>),
    ) {
        let scope = crate::delete_scope::Scope::new(&self.cx, &self.bucket, &object.object_name);
        let probe = target(&object.object_name, &object.version_id);
        let dsc = scope.decide_for(&probe, options, stored).await;
        if !dsc.replicate_any() {
            return;
        }
        if object.version_id.is_empty() {
            object.delete_marker_replication_status = dsc.pending_status();
        } else {
            object.version_purge_status = replication::VERSION_PURGE_PENDING.clone();
            object.version_purge_statuses = dsc.pending_status();
        }
        object.replicate_decision_str = dsc.string();
    }

    /// An object named twice is deleted once and answered twice.
    fn enqueue(&mut self, object: ObjectToDelete, index: usize) {
        match self.positions.get(&object) {
            Some(first) => {
                self.duplicates.insert(index, self.queue[*first].1);
            }
            None => {
                self.positions.insert(object.clone(), self.queue.len());
                self.queue.push((object, index));
            }
        }
    }
}

/// A version id must be the null version or a UUID.
fn check_version(object: &ObjectToDelete) -> Result<(), s3s::dto::Error> {
    let version = &object.version_id;
    if version.is_empty() || version == NULL_VERSION_ID || uuid::Uuid::parse_str(version).is_ok() {
        return Ok(());
    }
    let api = ERROR_CODES.to_api_err(ERR_NO_SUCH_VERSION);
    let message = format!("{} ({})", api.description, go_uuid_parse_err(version));
    Err(failure(&api, object, Some(message)))
}
