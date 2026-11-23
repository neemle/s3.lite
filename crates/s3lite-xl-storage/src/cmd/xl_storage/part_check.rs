
/// PartCheck names the part file checkPart looks at: part `partNum` below `path`/`dataDir` of `volumeDir`, expected
/// to hold `expectedSize` bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PartCheck<'a> {
    pub volume_dir: &'a str,
    pub path: &'a str,
    pub data_dir: &'a str,
    pub part_num: isize,
    pub expected_size: i64,
    pub skip_access_check: bool,
}
