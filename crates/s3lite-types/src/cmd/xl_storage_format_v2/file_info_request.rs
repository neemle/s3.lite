
/// What xlMetaV2::ToFileInfo looks for: the version (the latest one for an empty id) as a FileInfo.
pub struct FileInfoRequest<'a> {
    pub volume: &'a str,
    pub path: &'a str,
    pub version_id: &'a str,
    pub incl_free_vers: bool,
    pub all_parts: bool,
}
