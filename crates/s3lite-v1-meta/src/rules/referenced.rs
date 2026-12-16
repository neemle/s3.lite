use s3lite_stored_model::{DataDirectory, Journal, MetadataError, Version, VersionEntry, VersionId, VersionKind};

use super::inline;
use crate::body;

fn of_object(data_dir: DataDirectory, id: VersionId) -> [Vec<u8>; 2] {
    [inline::data_dir_key(&data_dir), inline::id_key(id)]
}

/// An object body that only fails a rule of its values still says which data it holds.
fn of_refused(body: &[u8]) -> Result<[Vec<u8>; 2], MetadataError> {
    let (id, data_dir) = body::object_names(body)?;
    Ok(of_object(DataDirectory::Id(data_dir), id))
}

fn push(names: &mut Vec<Vec<u8>>, entry: &VersionEntry) -> Result<(), MetadataError> {
    match (&entry.version, entry.listed.kind) {
        (_, VersionKind::DeleteMarker) => {}
        (Version::Object(object), VersionKind::Object) => {
            names.extend(of_object(DataDirectory::Id(object.data_dir), object.id));
        }
        (Version::Legacy(legacy), VersionKind::Legacy) => names.push(legacy.object.data_dir.clone()),
        (Version::Unreadable(found), VersionKind::Object) if matches!(found.reason, MetadataError::Invalid(_)) => {
            names.extend(of_refused(&found.body)?);
        }
        (Version::Unreadable(found), _) => return Err(found.reason),
        _ => return Err(MetadataError::Corrupt("header")),
    }
    Ok(())
}

pub(crate) fn data(journal: &Journal) -> Result<Vec<Vec<u8>>, MetadataError> {
    let mut names = Vec::new();
    journal.versions.iter().try_for_each(|entry| push(&mut names, entry))?;
    Ok(names)
}
