use crate::*;

// What one set reports for the object of a listed group.
#[derive(Clone)]
pub struct ListedFile {
    pub(super) file_info: FileInfo,
    pub(super) absent: bool,
}
