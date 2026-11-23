
/// DirectWrite describes where and how writeAllDirect writes: the file, its expected size, the open flags, the
/// topmost parent directory that is not created ("" is the drive root).
#[derive(Clone, Copy, Debug)]
pub(crate) struct DirectWrite<'a> {
    pub file_path: &'a str,
    pub file_size: i64,
    pub flags: i32,
    pub skip_parent: &'a str,
}
