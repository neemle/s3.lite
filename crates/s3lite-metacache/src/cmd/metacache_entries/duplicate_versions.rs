use s3lite_types::cmd::{
    XlMetaV2,
    XlMetaV2ShallowVersion,
};

// DuplicateVersions collects the versions of the entries that are merged into the best one.
pub(super) struct DuplicateVersions {
    // xl is the decoded metadata of the best entry, None while it is not known.
    pub(super) xl: Option<XlMetaV2>,
    pub(super) versions: Vec<Vec<XlMetaV2ShallowVersion>>,
}
