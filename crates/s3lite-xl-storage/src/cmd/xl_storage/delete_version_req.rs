use s3lite_types::cmd::{
    DeleteOptions,
    FileInfo,
};

// The target of DeleteVersion: the version `fi` of the object `path` in `volume`.
pub(crate) struct DeleteVersionReq<'a> {
    pub volume: &'a str,
    pub path: &'a str,
    pub fi: FileInfo,
    // force creating a new `xl.meta` to create a new delete marker
    pub force_del_marker: bool,
    pub opts: DeleteOptions,
}
