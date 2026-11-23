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
use crate::cmd::erasure_metadata_impls::tier_refuses::tier_refuses_delete_all;

impl FileInfo {
// IsRemote returns true if this object version's contents are in its remote
    // tier.
    pub fn is_remote(&self) -> bool {
        if self.transition_status != lifecycle::TRANSITION_COMPLETE {
            return false;
        }
        !is_restored_object_on_disk(&self.metadata)
    }
}

impl FileInfo {
// deleteAllTierRefuses: see tierRefusesDeleteAll.
    pub fn delete_all_tier_refuses(&self) -> bool {
        tier_refuses_delete_all(self.tier_free_version(), &self.transition_status, &self.transition_tier, &self.transitioned_obj_name)
    }
}
