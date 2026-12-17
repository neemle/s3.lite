use s3lite_stored_model::{MetadataError, VersionEntry};

use super::entry;
use super::fields::Fields;
use crate::body;
use crate::rules::rank::Header;
use crate::rules::seal::Sealer;
use crate::rules::upgrade;

const KEYS: [&str; 1] = ["Versions"];

/// The version a body of the first form holds, as the server's loader takes it: a body it refuses refuses the record.
fn converted(sealer: &Sealer<'_>, record: &[u8]) -> Result<VersionEntry, MetadataError> {
    body::check(record, sealer.naming.legacy_section()).map_err(|error| MetadataError::Refused(error.to_string()))?;
    let (mut version, stamp) = body::decode(record)?;
    upgrade::times(sealer.naming, &mut version);
    Ok(entry::presented(sealer.naming, sealer.stamped(version, stamp), record))
}

pub(super) fn versions(sealer: &Sealer<'_>, map: &[u8]) -> Result<Vec<VersionEntry>, MetadataError> {
    let fields = Fields::read(map, &KEYS)?;
    let Some(mut list) = fields.optional(0) else {
        return Ok(Vec::new());
    };
    let count = list.array()?;
    let next = |_| converted(sealer, list.raw().unwrap_or_default());
    let mut entries = (0..count).map(next).collect::<Result<Vec<_>, _>>()?;
    entries.sort_by(|first, second| Header::of(first).full_order(&Header::of(second)));
    Ok(entries)
}
