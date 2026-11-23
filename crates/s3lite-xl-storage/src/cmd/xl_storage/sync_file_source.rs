
/// SyncFileSource is the content of the blocking CreateFile: `size` bytes read from `reader`.
pub(crate) struct SyncFileSource<'a> {
    pub size: i64,
    pub reader: &'a mut (dyn std::io::Read + Send),
}
