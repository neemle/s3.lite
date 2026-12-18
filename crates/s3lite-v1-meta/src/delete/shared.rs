use s3lite_stored_model::{DataDirId, Journal, Version, VersionEntry, VersionId, VersionKind};
use s3lite_types::cmd::body_data_dir;

use crate::rules::inline;

/// The data directory a version names, read as the server reads it for this count: a body that cannot be read as a whole
/// still names the directory its object keeps its data in.
fn directory(entry: &VersionEntry) -> Option<[u8; 16]> {
    match &entry.version {
        Version::Object(object) => Some(object.data_dir.0),
        Version::Unreadable(unreadable) => body_data_dir(&unreadable.body),
        _ => None,
    }
}

/// How many other versions keep their data in the data directory: those of objects that hold data on the drive.
pub(super) fn count(journal: &Journal, id: VersionId, data_dir: DataDirId) -> usize {
    // an inlined version has no data directory to share
    let key = inline::id_text(id);
    if journal.inline.iter().any(|item| item.key == key) {
        return 0;
    }
    let holds = |entry: &VersionEntry| {
        let other = entry.listed.kind == VersionKind::Object && entry.listed.id != id && entry.flags.data_on_drive;
        other && directory(entry) == Some(data_dir.0)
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
