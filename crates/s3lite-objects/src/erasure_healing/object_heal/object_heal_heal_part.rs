use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::admin_types;
use crate::internal::grid;
use s3lite_ctx::Ctx;
use crate::erasure_healing::object_heal::heal_exit::HealExit;
use crate::erasure_healing::object_heal::heal_step::HealStep;
use crate::erasure_healing::object_heal::heal_plan::HealPlan;
use crate::erasure_healing::object_heal::disk_list::DiskList;
use crate::erasure_healing::object_heal::object_heal::ObjectHeal;
use crate::erasure_healing::object_heal::object_heal_functions::{describe_disks, describe_distribution};

impl<'a> ObjectHeal<'a> {
/// Returns a copy of the file info without erasure index, checksums and inline data.
    pub(super) fn clean_file_info(file_info: &FileInfo) -> FileInfo {
        let mut cleaned = file_info.clone();
        if !cleaned.is_remote() {
            cleaned.data = None;
            cleaned.erasure.index = 0;
            cleaned.erasure.checksums = Vec::new();
        }
        cleaned
    }

pub(super) fn refuse_distribution(&self, ctx: &Ctx, latest_meta: &FileInfo, errs: &[Option<Error>], online_disks: &DiskList) -> HealExit {
        let object = self.subject.object;
        let err = anyhow!(
            "unexpected file distribution ({}) from online disks ({}), looks like backend disks have been manually modified refusing to heal {}/{}({})",
            describe_distribution(&latest_meta.erasure.distribution),
            describe_disks(online_disks),
            object.bucket,
            object.object,
            self.subject.version_id
        );
        healing_log_once_if(ctx, &err, &["heal-object-online-disks"]);
        HealExit::Replaced(Box::new(self.set.default_heal_result(&self.subject, latest_meta, errs)), err)
    }

pub(super) async fn heal_parts(&self, ctx: &Ctx, plan: &mut HealPlan) -> HealStep<()> {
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

pub(super) async fn heal_part(&self, ctx: &Ctx, plan: &mut HealPlan, part_index: usize) -> HealStep<()> {
        let part = plan.latest_meta.parts[part_index].clone();
        // a part is healed up to its end: one of unknown length has none, and nothing may be rebuilt for it
        if part.size < 0 {
            return Err(HealExit::Failed(anyhow!("part {} of {}/{} has no length to heal it by", part.number, self.subject.object.bucket, self.subject.object.object)));
        }
        // a whole part is read: what each shard file holds of it is what is asked of every shard file
        let (shard_size, [till_offset, latest_file_size]) = plan.erasure.shard_sizes([part.size, plan.latest_meta.size]).map_err(HealExit::Failed)?;
        let (readers, prefer) = self.part_readers(plan, part_index, till_offset, shard_size);
        let mut writers = self.part_writers(plan, part.number, (shard_size, till_offset), latest_file_size);

        // Heal each part. erasure.Heal() will write the healed part to .<vendor>.sys/tmp/uuid/
        // which needs to be renamed later to the final location.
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

pub(super) fn part_readers(&self, plan: &HealPlan, part_index: usize, till_offset: i64, shard_size: i64) -> (Vec<Option<ReaderAtShared>>, Vec<bool>) {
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
            let spec = ShardReadSpec { volume: self.subject.object.bucket, file_path: &part_path, till_offset, algo: checksum_algo, shard_size };
            let reader = new_bitrot_reader(disk.clone(), data, &spec, checksum_info.hash);
            readers[index] = Some(Arc::new(tokio::sync::Mutex::new(reader)));
            prefer[index] = disk.hostname() == "";
        }
        (readers, prefer)
    }

/// The writers of the outdated disks for one part: temporary files, or in-memory buffers for inline data.
    // `sizes` are the bytes a shard takes of a full block and the bytes a part takes of one shard file; `latest_file_size` is
    // what the object takes of one, for the buffers of inline data.
    pub(super) fn part_writers(&self, plan: &mut HealPlan, part_number: usize, (shard_size, till_offset): (i64, i64), latest_file_size: i64) -> Vec<Option<ShardWriter>> {
        let mut writers: Vec<Option<ShardWriter>> = (0..plan.outdated_disks.len()).map(|_| None).collect();
        for index in 0..plan.outdated_disks.len() {
            let Some(disk) = plan.outdated_disks[index].clone() else { continue };
            let part_path = path_join(&[&plan.tmp_id, &plan.dst_data_dir, &format!("part.{part_number}")]);
            writers[index] = Some(if plan.inline_buffers.is_empty() {
                let io = plan.erasure.shard_io(self.set.deps.engine.drive_max_timeout());
                new_bitrot_writer(disk, &ShardFileSpec { origvolume: self.subject.object.bucket, volume: self.set.sys().tmp(), file_path: &part_path, length: till_offset, shard_size }, io)
            } else {
                let mut buffer = grid::get_byte_buffer_cap(latest_file_size as usize + 64);
                buffer.clear();
                let shared = Arc::new(std::sync::Mutex::new(buffer));
                plan.inline_buffers[index] = Some(shared.clone());
                new_streaming_bitrot_writer_buffer(shared, shard_size)
            });
        }
        writers
    }

/// Updates the metadata of the outdated disks that took the healed part; a disk that failed to write or to close is dropped.
    pub(super) fn record_healed_part(plan: &mut HealPlan, part: &ObjectPartInfo, writers: &[Option<ShardWriter>], close_errs: &[Option<Error>]) {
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
    pub(super) async fn commit(&mut self, ctx: &Ctx, mut plan: HealPlan) -> HealStep<()> {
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

pub(super) fn mark_drive_healed(&mut self, endpoint: &str) {
        for (before, after) in self.result.before.drives.iter().zip(self.result.after.drives.iter_mut()) {
            if before.endpoint == endpoint {
                after.state = admin_types::DRIVE_STATE_OK.to_string();
            }
        }
    }
}
