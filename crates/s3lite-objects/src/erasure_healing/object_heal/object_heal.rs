use crate::prelude::*;
use crate::*;
use crate::DanglingEvidence;
use crate::ErasureObjects;
use crate::is_all_not_found;
use crate::object_err_to_drive_state;
use crate::prelude::HashMap;
use crate::restore_heal_meta;
use crate::should_heal_object_on_disk;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::erasure_healing::object_heal::disk_list::DiskList;
use crate::erasure_healing::object_heal::namespace_lock::NamespaceLock;
use crate::erasure_healing::object_heal::heal_subject::HealSubject;
use crate::erasure_healing::object_heal::heal_exit::HealExit;
use crate::erasure_healing::object_heal::heal_step::HealStep;
use crate::erasure_healing::object_heal::object_state::ObjectState;
use crate::erasure_healing::object_heal::outdated_disks::OutdatedDisks;
use crate::erasure_healing::object_heal::heal_plan::HealPlan;
use crate::erasure_healing::object_heal::distribution_mismatch::DistributionMismatch;
use crate::erasure_healing::object_heal::object_heal_functions::describe_disks;

/// One heal pass over one object version under the object lock.
pub(super) struct ObjectHeal<'a> {
    pub(super) set: &'a ErasureObjects,
    pub(super) ctx: &'a Ctx,
    pub(super) subject: HealSubject<'a>,
    pub(super) options: &'a admin_types::HealOpts,
    pub(super) result: admin_types::HealResultItem,
    pub(super) tmp_id: Option<String>,
}

impl<'a> ObjectHeal<'a> {
pub(super) fn new(set: &'a ErasureObjects, ctx: &'a Ctx, subject: HealSubject<'a>, options: &'a admin_types::HealOpts) -> Self {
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

pub(super) async fn run(mut self) -> (admin_types::HealResultItem, Option<Error>) {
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

pub(super) fn settle(&mut self, outcome: HealStep<()>) -> (admin_types::HealResultItem, Option<Error>) {
        match outcome {
            Ok(()) | Err(HealExit::Finished) => (std::mem::take(&mut self.result), None),
            Err(HealExit::Failed(err)) => (std::mem::take(&mut self.result), Some(err)),
            Err(HealExit::Replaced(result, err)) => (*result, Some(err)),
        }
    }

pub(super) async fn lock(&self) -> Result<Option<NamespaceLock>> {
        if self.options.no_lock {
            return Ok(None);
        }
        let namespace_lock = self.set.new_ns_lock(self.subject.object.bucket, self.subject.object.object);
        let lock_context = namespace_lock.get_lock(self.ctx, &self.set.deps.operation_timeout).await?;
        Ok(Some((namespace_lock, lock_context)))
    }

pub(super) async fn heal_locked(&mut self, ctx: &Ctx) -> HealStep<()> {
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
    pub(super) async fn read_quorum_metadata(&self, ctx: &Ctx) -> HealStep<(Vec<FileInfo>, Vec<Option<Error>>, i64)> {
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
    pub(super) async fn dangling_exit(&self, parts_metadata: &Vec<FileInfo>, errs: &Vec<Option<Error>>, data_errs_by_part: Option<&HashMap<i32, Vec<i32>>>, quorum_error: Option<Error>) -> HealExit {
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

pub(super) fn to_signed_keys(data_errs_by_part: &HashMap<usize, Vec<i32>>) -> HashMap<i32, Vec<i32>> {
        data_errs_by_part.iter().map(|(part, errs)| (*part as i32, errs.clone())).collect()
    }

/// Picks the latest version the drives agree on and checks all its parts on all drives.
    pub(super) async fn select_latest(&mut self, ctx: &Ctx, mut parts_metadata: Vec<FileInfo>, errs: Vec<Option<Error>>, read_quorum: i64) -> HealStep<ObjectState> {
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

pub(super) fn prepare_erasure(&mut self, ctx: &Ctx, latest_meta: &FileInfo) -> HealStep<Erasure> {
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
    pub(super) fn find_outdated_disks(&mut self, state: &ObjectState) -> OutdatedDisks {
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

pub(super) fn cannot_heal(state: &ObjectState, xl_meta_to_heal_count: i64) -> bool {
        let latest = &state.latest_meta;
        let parity_blocks = latest.erasure.parity_blocks as i64;
        // An ETag that is the same for all objects gives the object a shot even though the dangling code would remove it.
        let metadata_lost = !latest.xlv1 && !latest.deleted && xl_meta_to_heal_count > parity_blocks && state.quorum_e_tag.is_empty();
        // Check if there is a part that lost its quorum.
        let part_lost = !latest.deleted && !latest.is_remote() && state.data_errs_by_part.values().any(|part_errs| count_part_not_success(part_errs) > parity_blocks);
        metadata_lost || part_lost
    }

/// Orders the drives and metadata by the distribution of the latest version and prepares the temporary location of the healed data.
    pub(super) fn build_plan(&self, ctx: &Ctx, state: ObjectState, erasure: Erasure, outdated: OutdatedDisks) -> HealStep<HealPlan> {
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
    pub(super) fn find_distribution_mismatch(latest_meta: &FileInfo, online_disks: &DiskList, outdated_disks: &DiskList, parts_metadata: &[FileInfo]) -> Option<DistributionMismatch<'static>> {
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
    pub(super) fn order_parts_metadata(latest_meta: &FileInfo, latest_disks: &DiskList, outdated_disks: &DiskList, mut parts_metadata: Vec<FileInfo>) -> (Vec<FileInfo>, Vec<FileInfo>) {
        let mut copy_parts_metadata: Vec<FileInfo> = vec![FileInfo::default(); parts_metadata.len()];
        for (index, _) in latest_disks.iter().enumerate().filter(|(_, disk)| disk.is_some()) {
            copy_parts_metadata[index] = parts_metadata[index].clone();
        }
        for (index, _) in outdated_disks.iter().enumerate().filter(|(_, disk)| disk.is_some()) {
            parts_metadata[index] = Self::clean_file_info(latest_meta);
        }
        (parts_metadata, copy_parts_metadata)
    }
}
