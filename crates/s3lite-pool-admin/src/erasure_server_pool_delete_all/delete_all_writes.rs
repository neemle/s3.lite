use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;

// deleteAllWrites collects, for the authorization of a batch purge, the
// writes it deletes: one of each distinct version ID and tags.
pub struct DeleteAllWrites {
    pub bucket: String,
    pub name: String,
    pub seen: HashSet<(String, String)>,
    pub versions: Vec<ObjectInfo>,
}

impl DeleteAllWrites {
// add adds the write file_info unless the collection holds one with its version ID and tags.
    pub fn add(&mut self, file_info: &FileInfo) {
        let key = (delete_all_version_id(&file_info.version_id), file_info.metadata.get(xhttp::AMZ_OBJECT_TAGGING).cloned().unwrap_or_default());
        if self.seen.insert(key) {
            self.versions.push(file_info.to_object_info(&NoDecrypter, &self.bucket, &self.name, true));
        }
    }
}
