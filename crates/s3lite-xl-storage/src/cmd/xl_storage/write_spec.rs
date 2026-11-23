
/// WriteSpec is the content of writeAll and friends: the bytes, whether to fdatasync them and the topmost parent
/// directory that is not created ("" is the drive root; writeAllMeta stages in the tmp volume and ignores it).
#[derive(Clone, Copy, Debug)]
pub(crate) struct WriteSpec<'a> {
    pub data: &'a [u8],
    pub sync: bool,
    pub skip_parent: &'a str,
}
