//! Which set of a pool holds an object, and which shard each drive of that set holds.

use crate::geometry::MAXIMUM_DRIVES;
use s3lite_stored_model::{SetHash, SetPlacement, ShardError};
use siphasher::sip::SipHasher24;

fn keyed(deployment: [u8; 16], name: &[u8]) -> u64 {
    let word = |from: usize| u64::from_le_bytes(std::array::from_fn(|i| deployment[from + i]));
    SipHasher24::new_with_keys(word(0), word(8)).hash(name)
}

pub fn set_of(name: &[u8], placement: &SetPlacement) -> Result<usize, ShardError> {
    let hash = match placement.hash {
        SetHash::SipHash => keyed(placement.deployment, name),
        SetHash::Crc32 => u64::from(crc32fast::hash(name)),
    };
    let set = hash.checked_rem(placement.sets as u64);
    set.map(|set| set as usize)
        .ok_or(ShardError::Invalid("a pool without sets"))
}

/// Bucket and name as one path, cleaned: no empty or `.` elements, and `..` takes back the element before it.
fn joined(bucket: &[u8], name: &[u8]) -> Vec<u8> {
    let mut elements: Vec<&[u8]> = Vec::new();
    for element in bucket
        .split(|byte| *byte == b'/')
        .chain(name.split(|byte| *byte == b'/'))
    {
        match element {
            b"" | b"." => {}
            b".." if elements.last().is_some_and(|last| *last != b"..") => {
                elements.pop();
            }
            _ => elements.push(element),
        }
    }
    elements.join(&b'/')
}

pub fn distribution(bucket: &str, name: &[u8], drives: usize) -> Result<Vec<u8>, ShardError> {
    if !(1..=MAXIMUM_DRIVES).contains(&drives) {
        return Err(ShardError::Invalid("a set holds 1 to 16 drives"));
    }
    let start = crc32fast::hash(&joined(bucket.as_bytes(), name)) as usize % drives;
    Ok((1..=drives).map(|i| 1 + ((start + i) % drives) as u8).collect())
}
