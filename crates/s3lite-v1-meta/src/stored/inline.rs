//! The section of inline data behind the metadata block, repaired and cut the way the server does it.
use std::collections::HashSet;

use s3lite_msgp as msgp;

const FORM: u8 = 1;
/// Above this many names and entries the server compares names by their text rather than by their bytes.
const FEW: usize = 5;

type Entry<'section> = (&'section [u8], &'section [u8]);

fn entry(bytes: &[u8]) -> Option<(Entry<'_>, &[u8])> {
    let (key, rest) = msgp::read_map_key_zc(bytes).ok()?;
    let (value, rest) = msgp::read_bytes_zc(rest).ok()?;
    (!key.is_empty()).then_some(((key, value), rest))
}

/// The entries that can be read, and whether they are all the section says it holds.
fn entries(section: &[u8]) -> (Vec<Entry<'_>>, bool) {
    let map = section.strip_prefix(&[FORM]);
    let Some((count, mut rest)) = map.and_then(|map| msgp::read_map_header_bytes(map).ok()) else {
        return (Vec::new(), section.is_empty());
    };
    let mut found = Vec::new();
    for _ in 0..count {
        let Some((next, after)) = entry(rest) else {
            return (found, false);
        };
        found.push(next);
        rest = after;
    }
    (found, true)
}

fn serialized(entries: &[Entry<'_>]) -> Vec<u8> {
    if entries.is_empty() {
        return Vec::new();
    }
    let out = msgp::append_map_header(vec![FORM], entries.len() as u32);
    entries.iter().fold(out, |out, (key, value)| {
        msgp::append_bytes(msgp::append_string_from_bytes(out, key), value)
    })
}

/// The section as a loaded record holds it: unchanged when it is sound, else what can be saved of it.
pub(super) fn loaded(section: &[u8]) -> Vec<u8> {
    let (found, sound) = entries(section);
    if sound { section.to_vec() } else { serialized(&found) }
}

/// The shard under `key`; the entries behind a broken one are not looked at.
pub(super) fn find<'section>(section: &'section [u8], key: &[u8]) -> Option<&'section [u8]> {
    let (found, _) = entries(section);
    found.into_iter().find(|(name, _)| *name == key).map(|(_, shard)| shard)
}

fn stale(found: &[Entry<'_>], names: &[String]) -> HashSet<String> {
    let listed = found.iter().map(|(key, _)| String::from_utf8_lossy(key).into_owned());
    let mut stale: HashSet<String> = listed.collect();
    for name in names {
        stale.remove(name);
    }
    stale
}

/// The loaded section without the entries no name refers to; None when nothing goes.
pub(super) fn without(section: &[u8], names: &[String]) -> Option<Vec<u8>> {
    let (mut found, _) = entries(section);
    let stale = stale(&found, names);
    let by_text = stale.len() > FEW && found.len() > FEW;
    let before = found.len();
    found.retain(|(key, _)| {
        if by_text {
            !stale.contains(String::from_utf8_lossy(key).as_ref())
        } else {
            !stale.iter().any(|name| name.as_bytes() == *key)
        }
    });
    (found.len() < before).then(|| serialized(&found))
}
