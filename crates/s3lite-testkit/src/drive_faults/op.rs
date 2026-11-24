
/// The drive operations a rule can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    AppendFile,
    CheckParts,
    CheckPartsCorrupt,
    CreateFile,
    Delete,
    DeleteBulk,
    DeleteVersion,
    DiskInfo,
    ListDir,
    ReadAll,
    ReadFile,
    ReadFileStream,
    ReadVersion,
    ReadXl,
    RenameData,
    RenameFile,
    UpdateMetadata,
    WalkDir,
    WriteAll,
    WriteMetadata,
}
