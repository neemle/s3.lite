use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::cmd::meta_decrypter::MetaDecrypter;
use crate::cmd::object_api_datatypes::{ObjectInfo, TransitionedObject};
use crate::cmd::object_api_errors::InvalidRange;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::subsys_log::internal_log_if;
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo};
use crate::prelude::{Error, Result};
use crate::reloc::erasure::{
    DEFAULT_BITROT_ALGORITHM, TIER_FVID, TIER_FV_MARKER, TIER_SKIP_FVID, X_SRV_DATA_MOV,
    X_SRV_HEALING,
};
use crate::reloc::ilm::{is_restored_object_on_disk, parse_restore_obj_status};
use crate::reloc::misc::{GLOBAL_SRV_DEFAULT_STORAGE_CLASS, clean_metadata, extract_e_tag};
use crate::reloc::replication::VersionPurgeStatusType;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use s3lite_kernel::domain::kernel::miscutil::ceil_frac;
use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, decode_dir_object, has_suffix};
use chrono::Utc;
use s3lite_ctx::Ctx;
use crate::internal::bucket::{lifecycle, replication};
use s3lite_kernel::domain::kernel::amztime;

impl ErasureInfo {
// GetChecksumInfo - get checksum of a part.
    pub fn get_checksum_info(&self, part_number: i64) -> ChecksumInfo {
        for sum in self.checksums.iter() {
            if sum.part_number as i64 == part_number {
                // Return the checksum
                return sum.clone();
            }
        }
        ChecksumInfo { algorithm: DEFAULT_BITROT_ALGORITHM, ..Default::default() }
    }

// ShardFileSize - returns final erasure size from original size.
    pub fn shard_file_size(&self, total_length: i64) -> i64 {
        if total_length == 0 {
            return 0;
        }
        if total_length == -1 {
            return -1;
        }
        // ErasureInfo can arrive zero-valued from an untrusted internode payload:
        // CheckParts and VerifyFile hand a wire-supplied FileInfo straight here.
        // A zero BlockSize would panic with an integer divide-by-zero, and
        // CheckParts evaluates this inside xioutil.WithDeadline - a bare goroutine
        // whose panic no recover() can reach, taking the whole process down.
        if self.block_size <= 0 || self.data_blocks <= 0 {
            return 0;
        }
        let num_shards = total_length / self.block_size;
        let last_block_size = total_length % self.block_size;
        let last_shard_size = ceil_frac(last_block_size, self.data_blocks as i64);
        num_shards * self.shard_size() + last_shard_size
    }

// ShardSize - returns actual shared size from erasure blockSize.
    pub fn shard_size(&self) -> i64 {
        ceil_frac(self.block_size, self.data_blocks as i64)
    }
}
