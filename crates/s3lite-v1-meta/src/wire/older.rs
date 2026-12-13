use s3lite_stored_model::{MetadataError, VersionEntry};

use super::entry;
use super::fields::Fields;
use crate::body;
use crate::rules::rank::Header;
use crate::rules::seal::Sealer;
use crate::rules::upgrade;

const KEYS: [&str; 1] = ["Versions"];
const METADATA_VERSION: u64 = 1;

fn converted(sealer: &Sealer<'_>, record: &[u8]) -> Result<VersionEntry, MetadataError> {
    let (mut version, stamp) = body::decode(record)?;
    if upgrade::apply(sealer.naming, &mut version, stamp, METADATA_VERSION) {
        return sealer.seal(version, stamp);
    }
    let carried = entry::carried(&version, stamp, record);
    Ok(VersionEntry {
        carried,
        ..sealer.stamped(version, stamp)
    })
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
