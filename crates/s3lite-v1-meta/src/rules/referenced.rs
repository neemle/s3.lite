use s3lite_stored_model::{DataDirectory, Journal, Version, VersionEntry, VersionKind};

use super::inline;

/// The names one version holds, for a version that is stored as this codec writes it; none for any other.
fn of_entry(entry: &VersionEntry) -> Option<Vec<Vec<u8>>> {
    if entry.carried.is_some() {
        return None;
    }
    match (&entry.version, entry.listed.kind) {
        (Version::DeleteMarker(_), VersionKind::DeleteMarker) => Some(Vec::new()),
        (Version::Object(object), VersionKind::Object) => {
            let data_dir = inline::data_dir_key(&DataDirectory::Id(object.data_dir));
            Some(vec![data_dir, inline::id_key(object.id)])
        }
        _ => None,
    }
}

pub(crate) fn data(journal: &Journal) -> Option<Vec<Vec<u8>>> {
    let named = |key: &[u8]| std::str::from_utf8(key).is_ok();
    if !journal.inline.iter().all(|item| named(&item.key)) {
        return None;
    }
    let names: Option<Vec<_>> = journal.versions.iter().map(of_entry).collect();
    names.map(|names| names.concat())
}
