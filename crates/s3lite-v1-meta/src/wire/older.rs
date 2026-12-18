use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, Version, VersionEntry};

use super::cursor::Cursor;
use super::entry;
use crate::body;
use crate::rules::rank::Header;
use crate::rules::seal::Sealer;
use crate::rules::upgrade;

const KEY: &[u8] = b"Versions";

/// Whether the version is an object with a negative size of a part: what the current loader holds back from a version, and
/// the server does not.
fn negative_part(version: &Version) -> bool {
    matches!(version, Version::Object(object) if object.parts.stored_sizes.iter().any(|size| *size < 0))
}

/// The version a body of the first form holds, as the server's loader takes it: a body it refuses refuses the record.
/// A body whose only fault is a negative size of a part is no reason to refuse the record: it is kept as it was written,
/// as an entry that cannot be read as a whole, as the current container keeps it.
fn converted(sealer: &Sealer<'_>, record: &[u8], at: u32) -> Result<VersionEntry, MetadataError> {
    let refused = |error| MetadataError::Refused(msgp::wrap_error(error, &["Versions", &at.to_string()]).to_string());
    body::check(record, sealer.naming.legacy_section()).map_err(refused)?;
    let decoded = body::decode(record).or_else(|error| match error {
        MetadataError::Invalid("part size") => body::decode_unchecked(record),
        other => Err(other),
    });
    let (mut version, stamp) = decoded?;
    upgrade::times(sealer.naming, &mut version);
    let entry = entry::presented(sealer.naming, sealer.stamped(version, stamp), record);
    Ok(if negative_part(&entry.version) { entry::guarded(&entry, record) } else { entry })
}

/// The versions of one "Versions" value: an array of the bodies of the first form.
fn listed(sealer: &Sealer<'_>, value: &[u8]) -> Result<Vec<VersionEntry>, MetadataError> {
    let mut list = Cursor::new(value);
    let count = list.array()?;
    let next = |at| converted(sealer, list.raw().unwrap_or_default(), at);
    let mut entries = (0..count).map(next).collect::<Result<Vec<_>, _>>()?;
    entries.sort_by(|first, second| Header::of(first).full_order(&Header::of(second)));
    Ok(entries)
}

/// The versions of the map of an older container. The server reads every "Versions" in it and refuses the record for
/// the first that is malformed; the last one stands.
pub(super) fn versions(sealer: &Sealer<'_>, map: &[u8]) -> Result<Vec<VersionEntry>, MetadataError> {
    let mut cursor = Cursor::new(map);
    let mut found = Vec::new();
    for _ in 0..cursor.map()? {
        let key = cursor.text()?;
        let value = cursor.raw()?;
        if key == KEY {
            found = listed(sealer, value)?;
        }
    }
    Ok(found)
}
