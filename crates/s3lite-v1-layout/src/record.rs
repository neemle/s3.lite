//! The drive format record: one JSON object, identity of the drive and of the drives of its pool.

use crate::uuid_text;
use s3lite_stored_model::{DeploymentId, Distribution, DriveFormat, DriveId, DrivePosition, LayoutError, PoolKind};
use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::marker::PhantomData;

const WRAPPER_VERSION: &str = "1";
const LAYOUT_VERSION: &str = "3";
const OLDER_LAYOUT_VERSIONS: [&str; 2] = ["1", "2"];
const KINDS: [(PoolKind, &str); 2] = [(PoolKind::Erasure, "xl"), (PoolKind::SingleDrive, "xl-single")];
const DISTRIBUTIONS: [(Distribution, &str); 3] = [
    (Distribution::SipHashParity, "SIPMOD+PARITY"),
    (Distribution::SipHash, "SIPMOD"),
    (Distribution::Crc32, "CRCMOD"),
];

/// A value that must be written as a JSON object: a derived reader alone also takes an array of its members.
#[derive(Default, Serialize)]
#[serde(transparent)]
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(source: D) -> Result<Self, D::Error> {
        source.deserialize_map(ObjectVisitor(PhantomData))
    }
}

struct ObjectVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
    type Value = Object<T>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, members: A) -> Result<Self::Value, A::Error> {
        T::deserialize(MapAccessDeserializer::new(members)).map(Object)
    }
}

/// A member with a default reads as empty when it is missing; `null` is refused for every member.
#[derive(Serialize, Deserialize)]
struct Wrapper {
    version: String,
    format: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    xl: Object<Pool>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Pool {
    version: String,
    this: String,
    sets: Vec<Vec<String>>,
    #[serde(rename = "distributionAlgo")]
    distribution: String,
}

/// Unknown members are passed over, but the whole record has to hold values: a number out of range or half a
/// surrogate pair anywhere makes it no record.
fn parse(record: &[u8]) -> Result<Object<Wrapper>, LayoutError> {
    let not_one = |_| LayoutError::CorruptedFormat("not a format record");
    serde_json::from_slice::<serde_json::Value>(record).map_err(not_one)?;
    serde_json::from_slice(record).map_err(not_one)
}

pub(crate) fn decode(record: &[u8]) -> Result<DriveFormat, LayoutError> {
    let Object(wrapper) = parse(record)?;
    check_versions(&wrapper)?;
    let Object(pool) = wrapper.xl;
    let set = |members: Vec<String>| members.into_iter().map(DriveId).collect();
    Ok(DriveFormat {
        kind: kind(&wrapper.format)?,
        deployment: deployment(wrapper.id)?,
        this: DriveId(pool.this),
        sets: pool.sets.into_iter().map(set).collect(),
        distribution: distribution(&pool.distribution)?,
    })
}

/// The older layout versions are converted before use, which is not done here.
fn check_versions(wrapper: &Wrapper) -> Result<(), LayoutError> {
    if wrapper.version != WRAPPER_VERSION {
        return Err(LayoutError::UnknownFormat);
    }
    match wrapper.xl.0.version.as_str() {
        LAYOUT_VERSION => Ok(()),
        older if OLDER_LAYOUT_VERSIONS.contains(&older) => Err(LayoutError::OlderFormat),
        _ => Err(LayoutError::UnknownFormat),
    }
}

fn kind(name: &str) -> Result<PoolKind, LayoutError> {
    let named = KINDS.iter().find(|(_, known)| *known == name);
    named
        .map(|(found, _)| *found)
        .ok_or(LayoutError::CorruptedFormat("format"))
}

fn kind_name(kind: PoolKind) -> &'static str {
    match kind {
        PoolKind::Erasure => KINDS[0].1,
        PoolKind::SingleDrive => KINDS[1].1,
    }
}

fn deployment(text: String) -> Result<Option<DeploymentId>, LayoutError> {
    if text.is_empty() {
        return Ok(None);
    }
    let bytes = uuid_text::any_form(&text).ok_or(LayoutError::CorruptedFormat("id"))?;
    Ok(Some(DeploymentId { text, bytes }))
}

fn distribution(name: &str) -> Result<Option<Distribution>, LayoutError> {
    if name.is_empty() {
        return Ok(None);
    }
    let named = DISTRIBUTIONS.iter().find(|(_, known)| *known == name);
    named
        .map(|(found, _)| Some(*found))
        .ok_or(LayoutError::CorruptedFormat("distributionAlgo"))
}

fn distribution_name(distribution: Distribution) -> &'static str {
    match distribution {
        Distribution::SipHashParity => DISTRIBUTIONS[0].1,
        Distribution::SipHash => DISTRIBUTIONS[1].1,
        Distribution::Crc32 => DISTRIBUTIONS[2].1,
    }
}

pub(crate) fn encode(format: &DriveFormat) -> Result<Vec<u8>, LayoutError> {
    let set = |members: &Vec<DriveId>| members.iter().map(|id| id.0.clone()).collect();
    let distribution = format.distribution.map_or("", distribution_name);
    let pool = Pool {
        version: LAYOUT_VERSION.to_string(),
        this: format.this.0.clone(),
        sets: format.sets.iter().map(set).collect(),
        distribution: distribution.to_string(),
    };
    let wrapper = Wrapper {
        version: WRAPPER_VERSION.to_string(),
        format: kind_name(format.kind).to_string(),
        id: format
            .deployment
            .as_ref()
            .map_or_else(String::new, |id| id.text.clone()),
        xl: Object(pool),
    };
    serde_json::to_string(&wrapper)
        .ok()
        .map(|text| escaped(&text))
        .ok_or(LayoutError::CorruptedFormat("not writable"))
}

/// The reference writes these five characters escaped; in a JSON record they occur inside strings only.
fn escaped(text: &str) -> Vec<u8> {
    let marks = [
        ('<', "\\u003c"),
        ('>', "\\u003e"),
        ('&', "\\u0026"),
        ('\u{2028}', "\\u2028"),
        ('\u{2029}', "\\u2029"),
    ];
    let replaced = marks
        .iter()
        .fold(text.to_string(), |text, (mark, escape)| text.replace(*mark, escape));
    replaced.into_bytes()
}

/// The first place the drive's identity is found, looking at no more entries of a set than the first set has.
pub(crate) fn position(format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
    let looked_at = format.sets.first().map_or(0, Vec::len);
    if format.this.0.is_empty() || format.this.0 == DriveId::OFFLINE {
        return Err(LayoutError::InconsistentDrive);
    }
    let in_set = |(set, members): (usize, &Vec<DriveId>)| {
        let drive = members.iter().take(looked_at).position(|id| *id == format.this)?;
        Some(DrivePosition { set, drive })
    };
    let found = format.sets.iter().enumerate().find_map(in_set);
    found.ok_or(LayoutError::InconsistentDrive)
}
