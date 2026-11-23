use crate::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle;

// restoreStage is the copy of one version that a native restore encoded into
// the tmp volume of the version's set, under tmpID/dataDir, before it takes
// the object lock.
#[derive(Clone, Default)]
pub struct RestoreStage {
    pub version_id: String,
    // fi is the version as the download read it: the commit only publishes
    // the copy for a version that still has this content, see
    // restoreSameContent.
    pub fi: FileInfo,
    pub tmp_id: String,
    pub data_dir: String,
    // staged tells, in the order of the version's erasure distribution,
    // which drives hold every part of the copy.
    pub staged: Vec<bool>,
    pub expiry: Timestamp,
    // request is set for an attempt that POST registered: days and date
    // are what it recorded. A direct caller keeps the version's own.
    pub request: bool,
    pub days: i64,
    pub date: String,
}

impl RestoreStage {
/// The stage of a restore of `file_info` that `request` asked for: fresh tmp and data directories, nothing staged yet.
    pub(super) fn new(file_info: &FileInfo, request: &RestoreObjectRequest, options: &ObjectOptions) -> RestoreStage {
        let mut state = RestoreStage {
            version_id: restore_version_id(&file_info.version_id),
            fi: file_info.clone(),
            tmp_id: must_get_uuid(),
            data_dir: must_get_uuid(),
            expiry: lifecycle::expected_expiry_time(Timestamp::now(), request.days as isize),
            ..Default::default()
        };
        if !options.transition.restore_date.is_empty() {
            state.request = true;
            state.days = request.days as i64;
            state.date = options.transition.restore_date.clone();
        }
        state
    }
}
