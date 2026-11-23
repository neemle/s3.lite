use crate::cmd::os_reliable::open_file_all;
use crate::prelude::Result;
use crate::cmd::xl_storage::err_error::write_open_error;
use crate::cmd::xl_storage::XlStorage;

impl XlStorage {
pub(crate) fn open_file(&self, file_path: &str, mode: i32, skip_parent: &str) -> Result<std::fs::File> {
        let mut skip_parent = skip_parent.to_string();
        if skip_parent == "" {
            skip_parent = self.drive_path.clone();
        }
        // Create top level directories if they don't exist, then open the file.
        open_file_all(&*self.host, file_path, mode, false, &skip_parent).map_err(write_open_error)
    }
}
