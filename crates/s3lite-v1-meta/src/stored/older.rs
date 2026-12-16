//! The containers before the index of versions: one map that holds every version, with inline data behind it from the
//! second form on. The server reads each version over the one before it and keeps its bytes as they are.
use anyhow::{Result, anyhow};
use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, StoredHeader, StoredRecord, StoredVersion};
use xxhash_rust::xxh64::xxh64;

use super::{MAGIC, MAJOR, derived, inline, loaded, refused};
use crate::body::{self, Value};
use crate::naming::V1Naming;

/// The bodies of these containers are read as bodies of this form.
const BODIES: u8 = 1;
const FIRST: &[u8] = b"1   ";
const UNKNOWN: &str = "unknown major metadata version";

/// The minor form of the container and what stands behind its signature.
fn minor_of(record: &[u8]) -> Result<(u16, &[u8])> {
    if record.len() <= 8 {
        return Err(anyhow!("xlMetaV2.Load xlMeta: no data"));
    }
    let Some((versions, rest)) = record
        .strip_prefix(MAGIC)
        .and_then(|rest| rest.split_first_chunk::<4>())
    else {
        let got = &record[..MAGIC.len()];
        return Err(anyhow!(
            "xlMetaV2.Load xlMeta: unknown XLv2 header, expected {MAGIC:?}, got {got:?}"
        ));
    };
    if versions == FIRST {
        return Ok((0, rest));
    }
    let major = u16::from_le_bytes([versions[0], versions[1]]);
    if major > MAJOR {
        return Err(anyhow!("xlMetaV2.Load xlMeta: unknown major version {major} found"));
    }
    if major < MAJOR {
        return Err(anyhow!(UNKNOWN));
    }
    Ok((u16::from_le_bytes([versions[2], versions[3]]), rest))
}

/// The map of versions, when its checksum holds, and the section of inline data behind it.
fn wrapped(minor: u16, rest: &[u8]) -> Result<(&[u8], Vec<u8>), MetadataError> {
    let length = rest.len();
    let (payload, mut after) = msgp::read_bytes_zc(rest)
        .map_err(|error| refused(anyhow!("xlMetaV2.Load version({minor}), bufLen({length}) {error}")))?;
    if minor >= 2 {
        let (expected, behind) = msgp::read_uint32_bytes(after)
            .map_err(|error| refused(anyhow!("xlMetaV2.Load version({minor}), loading CRC: {error}")))?;
        if xxh64(payload, 0) as u32 != expected {
            return Err(MetadataError::Damaged);
        }
        after = behind;
    }
    Ok((payload, inline::loaded(after)))
}

struct Reading<'naming> {
    naming: &'naming V1Naming,
    previous: Option<Value>,
}

impl Reading<'_> {
    /// The version at the start of `bytes`, and how long it is.
    fn version(&mut self, bytes: &[u8]) -> Result<usize> {
        let section = self.naming.legacy_section();
        let (mut version, length) = body::read(bytes, section, self.previous.take())?;
        loaded::normalised(self.naming, BODIES, &mut version);
        self.previous = Some(version);
        Ok(length)
    }

    fn header(&self) -> Result<StoredHeader, MetadataError> {
        let version = self.previous.as_ref().ok_or(MetadataError::Damaged)?;
        derived::header(self.naming, version)
    }

    /// The versions of the array at the start of `bytes`, and what follows it.
    fn versions<'record>(
        &mut self,
        bytes: &'record [u8],
    ) -> Result<(Vec<StoredVersion>, &'record [u8]), MetadataError> {
        let header = msgp::read_array_header_bytes(bytes);
        let (count, mut rest) = header.map_err(|error| refused(msgp::wrap_error(error, &["Versions"])))?;
        let mut found = Vec::new();
        for at in 0..count {
            let length = self
                .version(rest)
                .map_err(|error| refused(msgp::wrap_error(error, &["Versions", &at.to_string()])))?;
            let (body, after) = rest.split_at(length);
            let header = self.header()?;
            let body = body.to_vec();
            found.push(StoredVersion { header, body });
            rest = after;
        }
        Ok((found, rest))
    }
}

/// Whether the first version stands before the second.
fn before(first: &StoredHeader, second: &StoredHeader) -> bool {
    if first == second {
        return false;
    }
    if first.modified_ns != second.modified_ns {
        return first.modified_ns > second.modified_ns;
    }
    if first.kind != second.kind {
        return first.kind < second.kind;
    }
    let by_content = (first.signature, first.id, first.flags);
    by_content > (second.signature, second.id, second.flags)
}

fn newest_first(versions: &mut [StoredVersion]) {
    versions.sort_by(|left, right| {
        let later = before(&right.header, &left.header);
        later.cmp(&before(&left.header, &right.header))
    });
}

fn wrapping(error: anyhow::Error, context: &str) -> MetadataError {
    refused(msgp::wrap_error(error, &[context]))
}

fn map(naming: &V1Naming, bytes: &[u8]) -> Result<Vec<StoredVersion>, MetadataError> {
    let header = msgp::read_map_header_bytes(bytes);
    let (count, mut rest) = header.map_err(|error| wrapping(error, "loadLegacy.ReadMapHeader"))?;
    let mut reading = Reading { naming, previous: None };
    let mut found = Vec::new();
    for _ in 0..count {
        let key = msgp::read_map_key_zc(rest);
        let (key, value) = key.map_err(|error| wrapping(error, "loadLegacy.ReadMapKey"))?;
        rest = if key == b"Versions" {
            let (versions, after) = reading.versions(value)?;
            found = versions;
            after
        } else {
            msgp::skip(value).map_err(|error| wrapping(error, "loadLegacy.Skip"))?
        };
    }
    newest_first(&mut found);
    Ok(found)
}

pub(super) fn read(naming: &V1Naming, record: &[u8]) -> Result<StoredRecord, MetadataError> {
    let (minor, rest) = minor_of(record).map_err(refused)?;
    let (payload, inline) = match minor {
        0 => (rest, Vec::new()),
        1 | 2 => wrapped(minor, rest)?,
        _ => return Err(refused(UNKNOWN)),
    };
    let versions = map(naming, payload)?;
    Ok(StoredRecord { versions, inline })
}
