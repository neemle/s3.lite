
/// A part file and its metadata moving from the temporary location to its place under the upload.
pub struct PartRename<'a> {
    pub src_bucket: &'a str,
    pub src_entry: &'a str,
    pub dst_bucket: &'a str,
    pub dst_entry: &'a str,
    pub opts_meta: &'a [u8],
    pub write_quorum: isize,
    pub skip_parent: &'a str,
}
