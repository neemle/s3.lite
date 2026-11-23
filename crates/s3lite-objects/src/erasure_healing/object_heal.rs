use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::locking::RWLocker;
use anyhow::{Result, anyhow};
use crate::erasure;
use crate::erasure::ErasureObjects;
use crate::erasure_healing::part_01_healing_metric::{
    HEALING_METRIC_OBJECT, object_err_to_drive_state, should_heal_object_on_disk,
};
use crate::erasure_healing::part_03_impl_erasure_objects::is_all_not_found;
use crate::erasure_object::DanglingEvidence;
use crate::object_layer_deps::ObjectLayerDeps;
use crate::restore_generation_key::restore_heal_meta;
use s3lite_config::internal::config::drive;
use s3lite_erasure::cmd::{
    Erasure, PartsAudit, ReadAt, ReadPlan, ReaderAtShared, ShardFileSpec, ShardReadSpec,
    ShardWriter, VersionSource, check_object_with_all_parts, close_bitrot_readers,
    close_bitrot_writers, count_part_not_success, list_online_disks, new_bitrot_reader,
    new_bitrot_writer, new_erasure, new_streaming_bitrot_writer_buffer, object_quorum_from_meta,
    pick_valid_file_info, read_all_file_info, shuffle_check_parts, shuffle_disks,
    shuffle_parts_metadata,
};
use s3lite_erasure::env::EngineHost;
use s3lite_heal::{healing_metric_string, perform_heal_object};
use s3lite_kernel::domain::kernel::objnames::{decode_dir_object, encode_dir_object};
use s3lite_metacache::cmd::metacache_set::lock;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath};
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataStore, HostDecrypter, Type, namespace_lock};
use s3lite_service_core::cmd::hub_ports::{
    LifecycleSysHandle, NotificationRules, PoolsMaintenance, RemoteTargetAdministration,
    ReplicationStatsUpdates,
};
use s3lite_service_core::cmd::logging::healing_log_once_if;
use s3lite_service_core::cmd::pools_types::HealingMetric;
use s3lite_types::cmd::{
    CHECK_PART_SUCCESS, DeleteOptions, FileInfo, HTTPRangeSpecMethods, ObjectPartInfo,
    RenameOptions, endpoint, to_object_err,
};
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::locking::LockContext;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_xl_storage::cmd::{disk, rename};
use s3lite_xl_storage::host::XlStorageHost;
use std::collections::HashMap;
use std::sync::Arc;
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
use crate::admin_types;
use crate::internal::grid;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;

type DiskList = Vec<Option<Arc<dyn StorageAPI>>>;
type NamespaceLock = (Arc<dyn RWLocker>, LockContext);

/// The object version a heal pass works on, with the drives and endpoints of its erasure set.
pub struct HealSubject<'a> {
    pub object: ObjectRef<'a>,
    pub version_id: &'a str,
    pub disks: DiskList,
    pub endpoints: Vec<Endpoint>,
}

impl<'a> HealSubject<'a> {
    pub fn new(set: &ErasureObjects, object: ObjectRef<'a>, version_id: &'a str) -> Self {
        Self { object, version_id, disks: (set.get_disks)(), endpoints: (set.get_endpoints)() }
    }

    /// The error of an object that is gone: every heal looks an object up as a version (the null version when none is named).
    pub fn not_found_error(&self) -> Error {
        StorageError::FileVersionNotFound.into()
    }
}

/// Sends the outcome of a heal pass to the trace output.
pub struct HealTrace<'a> {
    metric: HealingMetric,
    start_time: Timestamp,
    object: ObjectRef<'a>,
    options: Option<&'a admin_types::HealOpts>,
}

impl<'a> HealTrace<'a> {
    pub fn new(metric: HealingMetric, start_time: Timestamp, object: ObjectRef<'a>, options: Option<&'a admin_types::HealOpts>) -> Self {
        Self { metric, start_time, object, options }
    }

    pub fn publish(&self, deps: &ObjectLayerDeps, err: Option<&Error>, result: Option<&admin_types::HealResultItem>) {
        let mut trace = admin_types::TraceInfo {
            trace_type: admin_types::TRACE_HEALING,
            time: self.start_time,
            node_name: deps.node.local_node_name(),
            func_name: format!("heal.{}", healing_metric_string(self.metric)),
            duration: (Timestamp::now() - self.start_time).to_std().unwrap_or_default(),
            path: path_join(&[self.object.bucket, &decode_dir_object(self.object.object)]),
            ..Default::default()
        };
        if let Some(options) = self.options {
            let mut custom: HashMap<String, String> = HashMap::new();
            custom.insert("dry".to_string(), format!("{}", options.dry_run));
            custom.insert("remove".to_string(), format!("{}", options.remove));
            custom.insert("mode".to_string(), format!("{}", options.scan_mode));
            trace.custom = custom;
            if let Some(result) = result {
                trace.custom.insert("version-id".to_string(), result.version_id.clone());
                trace.custom.insert("disks".to_string(), (result.disk_count as i64).to_string());
                trace.bytes = result.object_size;
            }
        }
        if let Some(err) = err {
            trace.error = err.to_string();
        }
        trace.heal_result = result.cloned();
        deps.tele.trace.publish(trace);
    }
}

impl ErasureObjects {
    // Heals an object by re-writing corrupt/missing erasure blocks.
    pub async fn perform_heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        // The deferred trace and audit run after the body.
        let trace = if self.deps.tele.trace.num_subscribers(admin_types::TRACE_HEALING) > 0 {
            Some(HealTrace::new(HEALING_METRIC_OBJECT, self.deps.clock.now(), object, Some(&options)))
        } else {
            None
        };

        let subject = HealSubject::new(self, object, version_id);
        let (result, err) = ObjectHeal::new(self, ctx, subject, &options).run().await;

        if let Some(trace) = trace {
            trace.publish(&self.deps, err.as_ref(), Some(&result));
        }
        self.audit_heal_object(ctx, &result, err.as_ref());
        (result, err)
    }
}

/// How a heal pass ended before the object was healed.
enum HealExit {
    /// Nothing is left to do; the result built so far stands.
    Finished,
    /// The pass failed; the result built so far stands.
    Failed(Error),
    /// The pass failed early; the result describes the drives as they were found.
    Replaced(Box<admin_types::HealResultItem>, Error),
}

impl From<Error> for HealExit {
    fn from(err: Error) -> Self {
        Self::Failed(err)
    }
}

type HealStep<T> = std::result::Result<T, HealExit>;

/// What the drives hold about the object and the reference version picked from it.
struct ObjectState {
    parts_metadata: Vec<FileInfo>,
    errs: Vec<Option<Error>>,
    online_disks: DiskList,
    latest_meta: FileInfo,
    quorum_e_tag: String,
    data_errs_by_disk: HashMap<usize, Vec<i32>>,
    data_errs_by_part: HashMap<usize, Vec<i32>>,
}

/// The drives that miss the latest version, with the count of those that need healing.
struct OutdatedDisks {
    disks: DiskList,
    to_heal_count: i64,
    xl_meta_to_heal_count: i64,
}

/// Everything the healing of the parts reads and updates.
struct HealPlan {
    latest_meta: FileInfo,
    parts_metadata: Vec<FileInfo>,
    copy_parts_metadata: Vec<FileInfo>,
    latest_disks: DiskList,
    outdated_disks: DiskList,
    disks_to_heal: i64,
    data_errs_by_part: HashMap<usize, Vec<i32>>,
    erasure: Erasure,
    tmp_id: String,
    src_data_dir: String,
    dst_data_dir: String,
    inline_buffers: Vec<Option<Arc<std::sync::Mutex<Vec<u8>>>>>,
}

/// Why a heal pass refuses to go on with the file distribution it found.
struct DistributionMismatch<'a> {
    source: &'a str,
    listing: String,
    log_id: &'a str,
}

/// One heal pass over one object version under the object lock.
struct ObjectHeal<'a> {
    set: &'a ErasureObjects,
    ctx: &'a Ctx,
    subject: HealSubject<'a>,
    options: &'a admin_types::HealOpts,
    result: admin_types::HealResultItem,
    tmp_id: Option<String>,
}

impl<'a> ObjectHeal<'a> {
    fn new(set: &'a ErasureObjects, ctx: &'a Ctx, subject: HealSubject<'a>, options: &'a admin_types::HealOpts) -> Self {
        let result = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_OBJECT,
            bucket: subject.object.bucket.to_string(),
            object: subject.object.object.to_string(),
            version_id: subject.version_id.to_string(),
            disk_count: subject.disks.len(),
            ..Default::default()
        };
        Self { set, ctx, subject, options, result, tmp_id: None }
    }

    async fn run(mut self) -> (admin_types::HealResultItem, Option<Error>) {
        let lock = match self.lock().await {
            Ok(lock) => lock,
            Err(err) => return (self.result, Some(err)),
        };
        let locked_ctx = lock.as_ref().map_or_else(|| self.ctx.clone(), |(_, lock_context)| lock_context.context());
        let outcome = self.heal_locked(&locked_ctx).await;
        let (result, err) = self.settle(outcome);

        // Deferred calls, in LIFO order: deleteAll(tmpID), lk.Unlock.
        if let Some(tmp_id) = &self.tmp_id {
            self.set.delete_all(self.set.sys().tmp(), tmp_id).await;
        }
        if let Some((namespace_lock, lock_context)) = lock {
            namespace_lock.unlock_exclusive(lock_context);
        }
        (result, err)
    }

    fn settle(&mut self, outcome: HealStep<()>) -> (admin_types::HealResultItem, Option<Error>) {
        match outcome {
            Ok(()) | Err(HealExit::Finished) => (std::mem::take(&mut self.result), None),
            Err(HealExit::Failed(err)) => (std::mem::take(&mut self.result), Some(err)),
            Err(HealExit::Replaced(result, err)) => (*result, Some(err)),
        }
    }

    async fn lock(&self) -> Result<Option<NamespaceLock>> {
        if self.options.no_lock {
            return Ok(None);
        }
        let namespace_lock = self.set.new_ns_lock(self.subject.object.bucket, self.subject.object.object);
        let lock_context = namespace_lock.get_lock(self.ctx, &self.set.deps.operation_timeout).await?;
        Ok(Some((namespace_lock, lock_context)))
    }

    async fn heal_locked(&mut self, ctx: &Ctx) -> HealStep<()> {
        let (parts_metadata, errs, read_quorum) = self.read_quorum_metadata(ctx).await?;
        let state = self.select_latest(ctx, parts_metadata, errs, read_quorum).await?;
        let erasure = self.prepare_erasure(ctx, &state.latest_meta)?;
        let outdated = self.find_outdated_disks(&state);
        if outdated.to_heal_count == 0 || self.options.dry_run {
            // Nothing to heal, or only the data on disk would be repaired and this is a dry run.
            return Err(HealExit::Finished);
        }
        if Self::cannot_heal(&state, outdated.xl_meta_to_heal_count) {
            return Err(self.dangling_exit(&state.parts_metadata, &state.errs, Some(&Self::to_signed_keys(&state.data_errs_by_part)), None).await);
        }
        let mut plan = self.build_plan(ctx, state, erasure, outdated)?;
        self.heal_parts(ctx, &mut plan).await?;
        self.tmp_id = Some(plan.tmp_id.clone()); // defer er.deleteAll(context.Background(), self.sys().tmp(), tmpID)
        self.commit(ctx, plan).await
    }

    /// Re-reads the metadata under the lock and checks that a read quorum of the drives agrees on it.
    async fn read_quorum_metadata(&self, ctx: &Ctx) -> HealStep<(Vec<FileInfo>, Vec<Option<Error>>, i64)> {
        let subject = &self.subject;
        let (parts_metadata, mut errs) = read_all_file_info(ctx, &subject.disks, &VersionSource { origbucket: "", bucket: subject.object.bucket, object: subject.object.object, version_id: subject.version_id, read_data: true, healing: true }).await;
        if is_all_not_found(&errs) {
            // Nothing to do, file is already gone.
            return Err(HealExit::Replaced(Box::new(self.set.default_heal_result(subject, &FileInfo::default(), &errs)), subject.not_found_error()));
        }
        match object_quorum_from_meta(ctx, &parts_metadata, &mut errs, self.set.default_parity_count as i64) {
            Ok((read_quorum, _)) => Ok((parts_metadata, errs, read_quorum)),
            // A metadata quorum failure must not delete dangling data in dry-run.
            Err(err) if self.options.dry_run => Err(HealExit::Replaced(Box::new(self.set.default_heal_result(subject, &FileInfo::default(), &errs)), err)),
            Err(err) => Err(self.dangling_exit(&parts_metadata, &errs, Some(&HashMap::new()), Some(err)).await),
        }
    }

    /// Deletes the object when it is dangling and reports the drives as they were found.
    /// `quorum_error` is the error to return when nothing can be deleted; without one the deletion error is returned.
    async fn dangling_exit(&self, parts_metadata: &Vec<FileInfo>, errs: &Vec<Option<Error>>, data_errs_by_part: Option<&HashMap<i32, Vec<i32>>>, quorum_error: Option<Error>) -> HealExit {
        let subject = &self.subject;
        let deleted = self
            .set
            .delete_if_dangling(subject.object.bucket, subject.object.object, DanglingEvidence { meta_arr: parts_metadata, errs, data_errs_by_part }, &ObjectOptions { version_id: subject.version_id.to_string(), ..Default::default() })
            .await;
        let no_errs: Vec<Option<Error>> = errs.iter().map(|_| None).collect();
        match deleted {
            // We did find a new dangling object.
            Ok(found) => HealExit::Replaced(Box::new(self.set.default_heal_result(subject, &found, &no_errs)), subject.not_found_error()),
            Err(delete_error) => {
                let (err, errs) = match quorum_error {
                    Some(quorum_error) => (quorum_error, no_errs),
                    None => {
                        let shared = s3lite_errkit::Shared::new(delete_error);
                        (shared.error(), errs.iter().map(|_| Some(shared.error())).collect())
                    }
                };
                HealExit::Replaced(Box::new(self.set.default_heal_result(subject, &FileInfo::default(), &errs)), err)
            }
        }
    }

    fn to_signed_keys(data_errs_by_part: &HashMap<usize, Vec<i32>>) -> HashMap<i32, Vec<i32>> {
        data_errs_by_part.iter().map(|(part, errs)| (*part as i32, errs.clone())).collect()
    }

    /// Picks the latest version the drives agree on and checks all its parts on all drives.
    async fn select_latest(&mut self, ctx: &Ctx, mut parts_metadata: Vec<FileInfo>, errs: Vec<Option<Error>>, read_quorum: i64) -> HealStep<ObjectState> {
        let subject = &self.subject;
        self.result.parity_blocks = self.result.disk_count - read_quorum as usize;
        self.result.data_blocks = read_quorum as usize;

        // List of disks having latest version of the object xl.meta (by modtime).
        let (mut online_disks, quorum_mod_time, quorum_e_tag) = list_online_disks(&subject.disks, &parts_metadata, &errs, read_quorum);

        // Latest FileInfo for reference. If a valid metadata is not present, it is as good as object not found.
        let latest_meta = pick_valid_file_info(ctx, &parts_metadata, quorum_mod_time, &quorum_e_tag, read_quorum)?;
        // The restore fields fence native restores and restored-copy cleanup.
        // Heal copies them only as a quorum of the drives holds them; while the
        // drives disagree, it waits rather than create a quorum for one side.
        let (latest_meta, restore_err) = restore_heal_meta(&parts_metadata, latest_meta, std::cmp::max(subject.disks.len() / 2 + 1, read_quorum as usize));
        if let Some(err) = restore_err {
            return Err(HealExit::Failed(to_object_err(err, &[subject.object.bucket, subject.object.object, subject.version_id])));
        }

        // No modtime quorum
        let filter_by_e_tag = !quorum_e_tag.is_empty();
        let (data_errs_by_disk, data_errs_by_part) = check_object_with_all_parts(
            ctx,
            &mut online_disks,
            &mut parts_metadata,
            &errs,
            &PartsAudit { latest_meta: &latest_meta, filter_by_e_tag, bucket: subject.object.bucket, object: subject.object.object, scan_mode: self.options.scan_mode },
        )
        .await;
        Ok(ObjectState { parts_metadata, errs, online_disks, latest_meta, quorum_e_tag, data_errs_by_disk, data_errs_by_part })
    }

    fn prepare_erasure(&mut self, ctx: &Ctx, latest_meta: &FileInfo) -> HealStep<Erasure> {
        let mut erasure = Erasure::default();
        if !latest_meta.deleted && !latest_meta.is_remote() {
            // Initialize erasure coding
            erasure = new_erasure(ctx, latest_meta.erasure.data_blocks, latest_meta.erasure.parity_blocks, latest_meta.erasure.block_size)?.with_pool(self.set.deps.byte_pool.clone());
        }
        let object = self.subject.object;
        self.result.object_size = latest_meta.to_object_info(&HostDecrypter(self.set.deps.host), object.bucket, object.object, true).get_actual_size()?;
        Ok(erasure)
    }

    /// Finds the number of disks with valid data, the per-drive data state and the outdated disks on which data needs to be healed.
    fn find_outdated_disks(&mut self, state: &ObjectState) -> OutdatedDisks {
        let mut outdated = OutdatedDisks { disks: vec![None; self.subject.disks.len()], to_heal_count: 0, xl_meta_to_heal_count: 0 };
        for index in 0..state.online_disks.len() {
            let (needs_heal, is_meta, reason) = should_heal_object_on_disk(state.errs[index].as_ref(), &state.data_errs_by_disk[&index], &state.parts_metadata[index], &state.latest_meta);
            if needs_heal {
                outdated.disks[index] = self.subject.disks[index].clone();
                outdated.to_heal_count += 1;
                outdated.xl_meta_to_heal_count += i64::from(is_meta);
            }
            let drive_state = object_err_to_drive_state(reason.as_ref().or(state.errs[index].as_ref()));
            let drive = admin_types::HealDriveInfo { uuid: String::new(), endpoint: self.subject.endpoints[index].string(), state: drive_state };
            self.result.before.drives.push(drive.clone());
            self.result.after.drives.push(drive);
        }
        outdated
    }

    fn cannot_heal(state: &ObjectState, xl_meta_to_heal_count: i64) -> bool {
        let latest = &state.latest_meta;
        let parity_blocks = latest.erasure.parity_blocks as i64;
        // An ETag that is the same for all objects gives the object a shot even though the dangling code would remove it.
        let metadata_lost = !latest.xlv1 && !latest.deleted && xl_meta_to_heal_count > parity_blocks && state.quorum_e_tag.is_empty();
        // Check if there is a part that lost its quorum.
        let part_lost = !latest.deleted && !latest.is_remote() && state.data_errs_by_part.values().any(|part_errs| count_part_not_success(part_errs) > parity_blocks);
        metadata_lost || part_lost
    }

    /// Orders the drives and metadata by the distribution of the latest version and prepares the temporary location of the healed data.
    fn build_plan(&self, ctx: &Ctx, state: ObjectState, erasure: Erasure, outdated: OutdatedDisks) -> HealStep<HealPlan> {
        let ObjectState { parts_metadata, errs, online_disks, latest_meta, data_errs_by_part, .. } = state;
        let OutdatedDisks { disks: outdated_disks, to_heal_count: disks_to_heal, .. } = outdated;

        if let Some(mismatch) = Self::find_distribution_mismatch(&latest_meta, &online_disks, &outdated_disks, &parts_metadata) {
            return Err(self.refuse_distribution(ctx, &latest_meta, &errs, &mismatch));
        }

        let distribution = &latest_meta.erasure.distribution;
        let latest_disks = shuffle_disks(&online_disks, distribution);
        let outdated_disks = shuffle_disks(&outdated_disks, distribution);
        let (parts_metadata, copy_parts_metadata) = Self::order_parts_metadata(&latest_meta, &latest_disks, &outdated_disks, shuffle_parts_metadata(&parts_metadata, distribution));

        // The source data dir shall be empty in case of XLV1; differentiate it from the destination data dir for readability.
        // The source one is used with newBitrotReader() to read existing content.
        let src_data_dir = latest_meta.data_dir.clone();
        let dst_data_dir = if latest_meta.xlv1 { must_get_uuid() } else { latest_meta.data_dir.clone() };
        // We write at temporary location and then rename to final location.
        let tmp_id = must_get_uuid();

        Ok(HealPlan {
            latest_meta,
            parts_metadata,
            copy_parts_metadata,
            latest_disks,
            outdated_disks,
            disks_to_heal,
            data_errs_by_part,
            erasure,
            tmp_id,
            src_data_dir,
            dst_data_dir,
            inline_buffers: Vec::new(),
        })
    }

    /// The first part of the file distribution of the latest version that does not match the drives or the metadata.
    fn find_distribution_mismatch(latest_meta: &FileInfo, online_disks: &DiskList, outdated_disks: &DiskList, parts_metadata: &[FileInfo]) -> Option<DistributionMismatch<'static>> {
        if latest_meta.deleted {
            return None;
        }
        let expected = latest_meta.erasure.distribution.len();
        if expected != online_disks.len() {
            return Some(DistributionMismatch { source: "online disks", listing: describe_disks(online_disks), log_id: "heal-object-online-disks" });
        }
        if expected != outdated_disks.len() {
            return Some(DistributionMismatch { source: "outdated disks", listing: describe_disks(outdated_disks), log_id: "heal-object-outdated-disks" });
        }
        (expected != parts_metadata.len()).then(|| DistributionMismatch { source: "metadata entries", listing: parts_metadata.len().to_string(), log_id: "heal-object-metadata-entries" })
    }

    /// The metadata of the drives that hold the latest version are kept as they are, the metadata of the outdated drives
    /// get the file info that is expected to be in quorum. Returns the metadata and the copy of the one of the latest drives.
    fn order_parts_metadata(latest_meta: &FileInfo, latest_disks: &DiskList, outdated_disks: &DiskList, mut parts_metadata: Vec<FileInfo>) -> (Vec<FileInfo>, Vec<FileInfo>) {
        let mut copy_parts_metadata: Vec<FileInfo> = vec![FileInfo::default(); parts_metadata.len()];
        for (index, _) in latest_disks.iter().enumerate().filter(|(_, disk)| disk.is_some()) {
            copy_parts_metadata[index] = parts_metadata[index].clone();
        }
        for (index, _) in outdated_disks.iter().enumerate().filter(|(_, disk)| disk.is_some()) {
            parts_metadata[index] = Self::clean_file_info(latest_meta);
        }
        (parts_metadata, copy_parts_metadata)
    }

    /// Returns a copy of the file info without erasure index, checksums and inline data.
    fn clean_file_info(file_info: &FileInfo) -> FileInfo {
        let mut cleaned = file_info.clone();
        if !cleaned.is_remote() {
            cleaned.data = None;
            cleaned.erasure.index = 0;
            cleaned.erasure.checksums = Vec::new();
        }
        cleaned
    }

    fn refuse_distribution(&self, ctx: &Ctx, latest_meta: &FileInfo, errs: &[Option<Error>], mismatch: &DistributionMismatch<'_>) -> HealExit {
        let object = self.subject.object;
        let err = anyhow!(
            "unexpected file distribution ({}) from {} ({}), looks like backend disks have been manually modified refusing to heal {}/{}({})",
            describe_distribution(&latest_meta.erasure.distribution),
            mismatch.source,
            mismatch.listing,
            object.bucket,
            object.object,
            self.subject.version_id
        );
        healing_log_once_if(ctx, &err, &[mismatch.log_id]);
        HealExit::Replaced(Box::new(self.set.default_heal_result(&self.subject, latest_meta, errs)), err)
    }

    async fn heal_parts(&self, ctx: &Ctx, plan: &mut HealPlan) -> HealStep<()> {
        if plan.latest_meta.deleted || plan.latest_meta.is_remote() {
            return Ok(());
        }
        if plan.latest_meta.inline_data() {
            plan.inline_buffers = (0..plan.outdated_disks.len()).map(|_| None).collect();
        }
        for part_index in 0..plan.latest_meta.parts.len() {
            self.heal_part(ctx, plan, part_index).await?;
        }
        Ok(())
    }

    async fn heal_part(&self, ctx: &Ctx, plan: &mut HealPlan, part_index: usize) -> HealStep<()> {
        let part = plan.latest_meta.parts[part_index].clone();
        let till_offset = plan.erasure.shard_file_offset(0, part.size, part.size);
        let (readers, prefer) = self.part_readers(plan, part_index, till_offset);
        let mut writers = self.part_writers(plan, part.number, till_offset);

        // Heal each part. erasure.Heal() will write the healed
        // part to .minio.sys/tmp/uuid/ which needs to be renamed
        // later to the final location.
        let heal_result = plan.erasure.heal(ctx, &mut writers, readers.clone(), &ReadPlan { total_length: part.size, prefer: &prefer }).await;
        let mut readers: Vec<Option<Box<dyn ReadAt>>> = readers.into_iter().map(|reader| reader.and_then(|shared| Arc::try_unwrap(shared).ok()).map(tokio::sync::Mutex::into_inner)).collect();
        close_bitrot_readers(&mut readers).await;
        let close_errs = close_bitrot_writers(&mut writers).await;
        heal_result?;

        Self::record_healed_part(plan, &part, &writers, &close_errs);

        // If all disks are having errors, we give up.
        if plan.disks_to_heal == 0 {
            let object = self.subject.object;
            return Err(HealExit::Failed(anyhow!("all drives had write errors, unable to heal {}/{}", object.bucket, object.object)));
        }
        Ok(())
    }

    fn part_readers(&self, plan: &HealPlan, part_index: usize, till_offset: i64) -> (Vec<Option<ReaderAtShared>>, Vec<bool>) {
        let part_number = plan.latest_meta.parts[part_index].number;
        let checksum_algo = plan.latest_meta.erasure.get_checksum_info(part_number as i64).algorithm;
        let part_errs = shuffle_check_parts(&plan.data_errs_by_part[&part_index], &plan.latest_meta.erasure.distribution);
        let mut readers: Vec<Option<ReaderAtShared>> = vec![None; plan.latest_disks.len()];
        let mut prefer: Vec<bool> = vec![false; plan.latest_disks.len()];
        for (index, disk) in plan.latest_disks.iter().enumerate() {
            let Some(disk) = disk else { continue };
            if part_errs[index] != CHECK_PART_SUCCESS {
                continue;
            }
            let checksum_info = plan.copy_parts_metadata[index].erasure.get_checksum_info(part_number as i64);
            let part_path = path_join(&[self.subject.object.object, &plan.src_data_dir, &format!("part.{part_number}")]);
            let data = plan.copy_parts_metadata[index].data.clone().unwrap_or_default();
            let spec = ShardReadSpec { volume: self.subject.object.bucket, file_path: &part_path, till_offset, algo: checksum_algo, shard_size: plan.erasure.shard_size() };
            let reader = new_bitrot_reader(disk.clone(), data, &spec, checksum_info.hash);
            readers[index] = Some(Arc::new(tokio::sync::Mutex::new(reader)));
            prefer[index] = disk.hostname() == "";
        }
        (readers, prefer)
    }

    /// The writers of the outdated disks for one part: temporary files, or in-memory buffers for inline data.
    fn part_writers(&self, plan: &mut HealPlan, part_number: usize, till_offset: i64) -> Vec<Option<ShardWriter>> {
        let mut writers: Vec<Option<ShardWriter>> = (0..plan.outdated_disks.len()).map(|_| None).collect();
        for index in 0..plan.outdated_disks.len() {
            let Some(disk) = plan.outdated_disks[index].clone() else { continue };
            let part_path = path_join(&[&plan.tmp_id, &plan.dst_data_dir, &format!("part.{part_number}")]);
            writers[index] = Some(if plan.inline_buffers.is_empty() {
                let io = plan.erasure.shard_io(self.set.deps.engine.drive_max_timeout());
                new_bitrot_writer(disk, &ShardFileSpec { origvolume: self.subject.object.bucket, volume: self.set.sys().tmp(), file_path: &part_path, length: till_offset, shard_size: plan.erasure.shard_size() }, io)
            } else {
                let mut buffer = grid::get_byte_buffer_cap(plan.erasure.shard_file_size(plan.latest_meta.size) as usize + 64);
                buffer.clear();
                // TODO(port): Go defers grid.PutByteBuffer(buf) here (buffer aliases bytes.Buffer)
                let shared = Arc::new(std::sync::Mutex::new(buffer));
                plan.inline_buffers[index] = Some(shared.clone());
                new_streaming_bitrot_writer_buffer(shared, plan.erasure.shard_size())
            });
        }
        writers
    }

    /// Updates the metadata of the outdated disks that took the healed part; a disk that failed to write or to close is dropped.
    fn record_healed_part(plan: &mut HealPlan, part: &ObjectPartInfo, writers: &[Option<ShardWriter>], close_errs: &[Option<Error>]) {
        for index in 0..plan.outdated_disks.len() {
            if plan.outdated_disks[index].is_none() {
                continue;
            }

            // A non-nil stale disk which did not receive a healed part checksum had a write error,
            // or got an error on Close(); it is not written to for the remaining parts.
            if writers[index].is_none() || close_errs[index].is_some() {
                plan.outdated_disks[index] = None;
                plan.disks_to_heal -= 1;
                continue;
            }

            let inline_buffer = plan.inline_buffers.get(index).and_then(Option::as_ref);
            let metadata = &mut plan.parts_metadata[index];
            metadata.data_dir = plan.dst_data_dir.clone();
            metadata.add_object_part_info(ObjectPartInfo {
                number: part.number,
                size: part.size,
                actual_size: part.actual_size,
                mod_time: part.mod_time.clone(),
                index: part.index.clone(),
                checksums: part.checksums.clone().filter(|checksums| !checksums.is_empty()),
                ..Default::default()
            });
            if let Some(buffer) = inline_buffer {
                metadata.data = Some(buffer.lock().unwrap().clone());
                metadata.set_inline_data();
            } else {
                metadata.data = None;
            }
        }
    }

    /// Renames the healed data from the temporary location to the actual location on every outdated disk.
    async fn commit(&mut self, ctx: &Ctx, mut plan: HealPlan) -> HealStep<()> {
        let object = self.subject.object;
        for index in 0..plan.outdated_disks.len() {
            let Some(disk) = plan.outdated_disks[index].clone() else { continue };

            // record the index of the updated disks
            plan.parts_metadata[index].erasure.index = index + 1;

            // Attempt a rename now from healed data to final location.
            plan.parts_metadata[index].set_healing();
            let rename = RenameMove { src: StoragePath::new(self.set.sys().tmp().to_string(), plan.tmp_id.to_string()), dst: StoragePath::new(object.bucket.to_string(), object.object.to_string()) };
            disk.rename_data(ctx, rename, plan.parts_metadata[index].clone(), RenameOptions::default()).await?;

            // - Remove any remaining parts from outdated disks from before transition.
            if plan.parts_metadata[index].is_remote() {
                let remaining = path_join(&[&encode_dir_object(object.object), &plan.parts_metadata[index].data_dir]);
                let _ = disk.delete(ctx, object.bucket.to_string(), remaining, DeleteOptions { immediate: true, recursive: true, ..Default::default() }).await;
            }

            self.mark_drive_healed(&disk.endpoint().string());
        }
        Ok(())
    }

    fn mark_drive_healed(&mut self, endpoint: &str) {
        for (before, after) in self.result.before.drives.iter().zip(self.result.after.drives.iter_mut()) {
            if before.endpoint == endpoint {
                after.state = admin_types::DRIVE_STATE_OK.to_string();
            }
        }
    }
}

fn describe_disks(disks: &DiskList) -> String {
    format!("[{}]", disks.iter().map(|disk| disk.as_ref().map_or("<nil>".to_string(), |disk| disk.string())).collect::<Vec<_>>().join(" "))
}

fn describe_distribution(distribution: &[usize]) -> String {
    format!("[{}]", distribution.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "))
}
