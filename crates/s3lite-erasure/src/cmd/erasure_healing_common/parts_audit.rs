use s3lite_types::cmd::FileInfo;
use crate::admin_types;

// The object `bucket`/`object` whose copies on the drives are audited, the newest metadata of it (`latest_meta`) and how
// the copies are compared and scanned.
#[derive(Clone, Copy)]
pub struct PartsAudit<'a> {
    pub latest_meta: &'a FileInfo,
    pub filter_by_e_tag: bool,
    pub bucket: &'a str,
    pub object: &'a str,
    pub scan_mode: admin_types::HealScanMode,
}
