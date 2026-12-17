use s3lite_stored_model::{DataDirId, Journal, Version, VersionEntry, VersionId, VersionKind};

use crate::rules::inline;

/// How many other versions keep their data in the data directory: those of objects that hold data on the drive.
pub(super) fn count(journal: &Journal, id: VersionId, data_dir: DataDirId) -> usize {
    // an inlined version has no data directory to share
    let key = inline::id_text(id);
    if journal.inline.iter().any(|item| item.key == key) {
        return 0;
    }
    let holds = |entry: &VersionEntry| {
        let same = matches!(&entry.version, Version::Object(object) if object.data_dir == data_dir);
        entry.listed.kind == VersionKind::Object && entry.listed.id != id && entry.flags.data_on_drive && same
    };
    journal.versions.iter().filter(|entry| holds(entry)).count()
}

/// The data directory a removed version leaves behind: none while another version keeps its data there.
pub(super) fn left_behind(journal: &Journal, id: VersionId, data_dir: DataDirId) -> String {
    if count(journal, id, data_dir) > 0 {
        return String::new();
    }
    uuid::Uuid::from_bytes(data_dir.0).to_string()
}
