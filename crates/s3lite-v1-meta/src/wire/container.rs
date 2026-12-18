use s3lite_msgp as msgp;
use s3lite_stored_model::{Journal, MetadataError, VersionEntry};
use xxhash_rust::xxh64::xxh64;

use super::cursor::Cursor;
use super::header;
use super::{entry, inline, older};
use crate::naming::V1Naming;
use crate::rules::rank::Header;
use crate::rules::seal::Sealer;

const MAGIC: &[u8] = b"XL2 ";
const FIRST_FORM: &[u8] = b"1   ";
const MAJOR: u16 = 1;
const MINOR: u16 = 3;
const CURRENT: u64 = 3;
const LONG_BINARY: u8 = 0xc6;
const CHECKSUM: u8 = 0xce;

fn minor_form(record: &[u8]) -> Result<(u16, &[u8]), MetadataError> {
    let rest = record.strip_prefix(MAGIC).ok_or(MetadataError::Unrecognized)?;
    let (versions, rest) = rest.split_first_chunk::<4>().ok_or(MetadataError::Unrecognized)?;
    if versions == FIRST_FORM {
        return Ok((0, rest));
    }
    match u16::from_le_bytes([versions[0], versions[1]]) {
        MAJOR => Ok((u16::from_le_bytes([versions[2], versions[3]]), rest)),
        0 => Err(MetadataError::OlderForm),
        _ => Err(MetadataError::NewerForm),
    }
}

fn block<'record>(cursor: &mut Cursor<'record>, checked: bool) -> Result<&'record [u8], MetadataError> {
    let block = cursor.binary().map_err(|_| MetadataError::Corrupt("length"))?;
    let expected = if checked { cursor.checksum()? } else { 0 };
    if checked && xxh64(block, 0) as u32 != expected {
        return Err(MetadataError::Corrupt("checksum"));
    }
    Ok(block)
}

fn block_versions(cursor: &mut Cursor<'_>) -> Result<(u64, u64), MetadataError> {
    let (of_headers, of_bodies) = (cursor.uint()?, cursor.uint()?);
    if of_headers > CURRENT || of_bodies > CURRENT {
        return Err(MetadataError::NewerForm);
    }
    if of_headers == 0 {
        return Err(MetadataError::OlderForm);
    }
    Ok((of_headers, of_bodies))
}

fn versions(sealer: &Sealer<'_>, block: &[u8]) -> Result<(Vec<VersionEntry>, Held), MetadataError> {
    let mut cursor = Cursor::new(block);
    let (of_headers, of_bodies) = block_versions(&mut cursor)?;
    let count = usize::try_from(cursor.int()?).map_err(|_| MetadataError::Corrupt("version count"))?;
    if count > cursor.rest().len() {
        return Err(MetadataError::Corrupt("version count"));
    }
    let next = |_| {
        let header = header::decode(cursor.binary()?, of_headers)?;
        entry::read(sealer, header, cursor.binary()?, of_bodies)
    };
    // what follows the declared versions is not read, as the server does not read it
    (0..count).map(next).collect::<Result<Vec<_>, _>>().map(|entries| (entries, Held::Indexed(of_bodies)))
}

fn journal(versions: Vec<VersionEntry>, section: &[u8]) -> Journal {
    let (inline, inline_tail) = inline::decode(section);
    Journal {
        versions,
        inline,
        inline_tail,
    }
}

/// How the server holds the versions of a record it loaded, which tells what bytes it hashes them from: the bodies of an
/// older container stay as they were read, those of an indexed record are as the server wrote them when it loaded the record,
/// of the form the record says.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Held {
    Raw,
    Indexed(u64),
}

fn framed(sealer: &Sealer<'_>, rest: &[u8], minor: u16) -> Result<(Journal, Held), MetadataError> {
    let mut cursor = Cursor::new(rest);
    let found = block(&mut cursor, minor >= 2)?;
    let (entries, bodies) = if minor < MINOR {
        (older::versions(sealer, found)?, Held::Raw)
    } else {
        versions(sealer, found)?
    };
    Ok((journal(entries, cursor.rest()), bodies))
}

pub(crate) fn decode(sealer: &Sealer<'_>, record: &[u8]) -> Result<Journal, MetadataError> {
    decode_bodied(sealer, record).map(|(journal, _)| journal)
}

/// The journal of a record and the form its bodies are of, which tells how the server reads them again.
pub(crate) fn decode_bodied(sealer: &Sealer<'_>, record: &[u8]) -> Result<(Journal, Held), MetadataError> {
    let (minor, rest) = minor_form(record)?;
    if minor == 0 {
        return Ok((journal(older::versions(sealer, rest)?, &[]), Held::Raw));
    }
    framed(sealer, rest, minor)
}

fn block_of(naming: &V1Naming, entries: &[VersionEntry]) -> Vec<u8> {
    let block = msgp::append_uint64(msgp::append_uint64(Vec::new(), CURRENT), CURRENT);
    let block = msgp::append_int(block, entries.len() as i64);
    entries.iter().fold(block, |block, found| {
        let block = msgp::append_bytes(block, &header::encode(&Header::of(found)));
        msgp::append_bytes(block, &entry::body_of(naming, found))
    })
}

pub(crate) fn encode(naming: &V1Naming, journal: &Journal) -> Vec<u8> {
    let block = block_of(naming, &journal.versions);
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&MAJOR.to_le_bytes());
    out.extend_from_slice(&MINOR.to_le_bytes());
    out.push(LONG_BINARY);
    out.extend_from_slice(&(block.len() as u32).to_be_bytes());
    out.extend_from_slice(&block);
    out.push(CHECKSUM);
    out.extend_from_slice(&(xxh64(&block, 0) as u32).to_be_bytes());
    inline::append(out, &journal.inline, &journal.inline_tail)
}
