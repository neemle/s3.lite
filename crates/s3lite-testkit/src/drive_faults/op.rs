
/// The drive operations a rule can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    CheckParts,
    CheckPartsCorrupt,
    CreateFile,
    DeleteVersion,
    DiskInfo,
    ReadVersion,
    ReadXl,
    RenameData,
    RenameFile,
    UpdateMetadata,
    WriteMetadata,
}
