use crate::prelude::*;
use crate::*;
use crate::prelude::HashMap;
use crate::erasure_healing::object_dangling::{dangling_meta_errs_count, dangling_part_errs_count};

/// What the drives report about an object, to judge whether it is dangling.
pub(super) struct DanglingEvidence {
    pub(super) meta_drives: usize,
    pub(super) err_drives: usize,
    pub(super) not_found_meta_errs: i64,
    pub(super) non_actionable_meta_errs: i64,
    pub(super) not_found_parts_errs: i64,
    pub(super) non_actionable_parts_errs: i64,
}

impl DanglingEvidence {
pub(super) fn gather(meta_arr: &[FileInfo], errs: &[Option<Error>], data_errs_by_part: &HashMap<usize, Vec<i32>>) -> Self {
        // We can consider an object data not reliable
        // when xl.meta is not found in read quorum disks.
        // or when xl.meta is not readable in read quorum disks.
        let (not_found_meta_errs, non_actionable_meta_errs) = dangling_meta_errs_count(errs);

        let (mut not_found_parts_errs, mut non_actionable_parts_errs) = (0i64, 0i64);
        for data_errs in data_errs_by_part.values() {
            let (not_found, non_actionable) = dangling_part_errs_count(data_errs);
            if not_found > not_found_parts_errs {
                not_found_parts_errs = not_found;
                non_actionable_parts_errs = non_actionable;
            }
        }
        Self { meta_drives: meta_arr.len(), err_drives: errs.len(), not_found_meta_errs, non_actionable_meta_errs, not_found_parts_errs, non_actionable_parts_errs }
    }

pub(super) fn is_dangling(&self, valid_meta: &FileInfo) -> bool {
        if !valid_meta.is_valid() {
            // validMeta is invalid because all xl.meta is missing apparently
            // we should figure out if dataDirs are also missing > dataBlocks.
            //
            // Not using parity to ensure that we do not delete
            // any valid content, if any is recoverable. But if
            // notFoundDataDirs are already greater than the data
            // blocks all bets are off and it is safe to purge.
            //
            // This is purely a defensive code, ideally parityBlocks
            // is sufficient, however we can't know that since we
            // do have the FileInfo{}. Otherwise we have no idea what this file is, leave it as is.
            return self.not_found_parts_errs > self.meta_drives.div_ceil(2) as i64;
        }

        if self.non_actionable_meta_errs > 0 || self.non_actionable_parts_errs > 0 {
            return false;
        }

        if valid_meta.deleted {
            // notFoundPartsErrs is ignored since
            // - delete marker does not have any parts
            return self.not_found_meta_errs > self.err_drives.div_ceil(2) as i64;
        }

        // TODO: It is possible to replay the object via just single
        // xl.meta file, considering quorum number of data-dirs are still
        // present on other drives.
        //
        // However this requires a bit of a rewrite, leave this up for
        // future work.
        let parity_blocks = valid_meta.erasure.parity_blocks as i64;
        // All xl.meta is beyond parity blocks missing, this is dangling.
        let meta_lost = self.not_found_meta_errs > 0 && self.not_found_meta_errs > parity_blocks;
        // All data-dir is beyond parity blocks missing, this is dangling.
        let data_lost = !valid_meta.is_remote() && self.not_found_parts_errs > 0 && self.not_found_parts_errs > parity_blocks;
        meta_lost || data_lost
    }
}
