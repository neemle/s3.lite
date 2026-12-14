//! The drive format record: one JSON object, identity of the drive and of the drives of its pool.

use crate::uuid_text;
use s3lite_stored_model::{DeploymentId, Distribution, DriveFormat, DriveId, DrivePosition, LayoutError};
use serde::de::value::MapAccessDeserializer;
use serde::de::{Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::marker::PhantomData;

const WRAPPER_VERSION: &str = "1";
const LAYOUT_VERSION: &str = "3";
const OLDER_LAYOUT_VERSIONS: [&str; 2] = ["1", "2"];
const DISTRIBUTIONS: [(Distribution, &str); 3] = [
    (Distribution::SipHashParity, "SIPMOD+PARITY"),
    (Distribution::SipHash, "SIPMOD"),
    (Distribution::Crc32, "CRCMOD"),
];

/// A value that must be written as a JSON object: a derived reader alone also takes an array of its members.
#[derive(Serialize)]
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

/// The members are optional where an older form lacks them, so that form is told apart from damage.
#[derive(Serialize, Deserialize)]
struct Wrapper {
    version: String,
    format: String,
    id: Option<String>,
    xl: Object<Pool>,
}

#[derive(Serialize, Deserialize)]
struct Pool {
    version: String,
    this: Option<String>,
    sets: Option<Vec<Vec<String>>>,
    #[serde(rename = "distributionAlgo")]
    distribution: Option<String>,
}

pub(crate) fn decode(record: &[u8]) -> Result<DriveFormat, LayoutError> {
    let Object(wrapper) = serde_json::from_slice::<Object<Wrapper>>(record)
        .map_err(|_| LayoutError::CorruptedFormat("not a format record"))?;
    check_versions(&wrapper)?;
    let Object(pool) = wrapper.xl;
    let missing = LayoutError::CorruptedFormat("missing member");
    let deployment = deployment(&wrapper.id.ok_or(missing)?)?;
    let format = DriveFormat {
        deployment,
        this: drive(&pool.this.ok_or(missing)?)?,
        sets: sets(&pool.sets.ok_or(missing)?)?,
        distribution: distribution(&pool.distribution.ok_or(missing)?)?,
    };
    if wrapper.format != kind(&format.sets)? {
        return Err(LayoutError::CorruptedFormat("format"));
    }
    Ok(format)
}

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

fn deployment(text: &str) -> Result<Option<DeploymentId>, LayoutError> {
    if text.is_empty() {
        return Ok(None);
    }
    let id = uuid_text::read(text).ok_or(LayoutError::CorruptedFormat("id"))?;
    Ok(Some(DeploymentId(id)))
}

fn drive(text: &str) -> Result<DriveId, LayoutError> {
    uuid_text::read(text)
        .map(DriveId)
        .ok_or(LayoutError::CorruptedFormat("drive id"))
}

fn sets(texts: &[Vec<String>]) -> Result<Vec<Vec<DriveId>>, LayoutError> {
    let set = |members: &Vec<String>| members.iter().map(|text| drive(text)).collect();
    texts.iter().map(set).collect()
}

fn distribution(name: &str) -> Result<Distribution, LayoutError> {
    let named = DISTRIBUTIONS.iter().find(|(_, known)| *known == name);
    named
        .map(|(found, _)| *found)
        .ok_or(LayoutError::CorruptedFormat("distributionAlgo"))
}

fn distribution_name(distribution: Distribution) -> &'static str {
    match distribution {
        Distribution::SipHashParity => DISTRIBUTIONS[0].1,
        Distribution::SipHash => DISTRIBUTIONS[1].1,
        Distribution::Crc32 => DISTRIBUTIONS[2].1,
    }
}

/// The `format` member the sets call for; sets of another shape make no record.
fn kind(sets: &[Vec<DriveId>]) -> Result<&'static str, LayoutError> {
    let size = sets.first().map_or(0, Vec::len);
    let even = sets.iter().all(|set| set.len() == size);
    match size {
        1 if sets.len() == 1 => Ok("xl-single"),
        2..=16 if even => Ok("xl"),
        _ => Err(LayoutError::CorruptedFormat("sets")),
    }
}

pub(crate) fn encode(format: &DriveFormat) -> Result<Vec<u8>, LayoutError> {
    let text = |id: &DriveId| uuid_text::write(id.0);
    let set = |members: &Vec<DriveId>| members.iter().map(text).collect();
    let pool = Pool {
        version: LAYOUT_VERSION.to_string(),
        this: Some(text(&format.this)),
        sets: Some(format.sets.iter().map(set).collect()),
        distribution: Some(distribution_name(format.distribution).to_string()),
    };
    let wrapper = Wrapper {
        version: WRAPPER_VERSION.to_string(),
        format: kind(&format.sets)?.to_string(),
        id: Some(format.deployment.map_or_else(String::new, |id| uuid_text::write(id.0))),
        xl: Object(pool),
    };
    serde_json::to_vec(&wrapper)
        .ok()
        .ok_or(LayoutError::CorruptedFormat("not writable"))
}

pub(crate) fn position(format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
    let at = |(set, members): (usize, &Vec<DriveId>)| {
        let here = |(drive, id): (usize, &DriveId)| (*id == format.this).then_some(DrivePosition { set, drive });
        members.iter().enumerate().filter_map(here).collect::<Vec<_>>()
    };
    let found: Vec<DrivePosition> = format.sets.iter().enumerate().flat_map(at).collect();
    match found.as_slice() {
        [only] if format.this != DriveId::OFFLINE => Ok(*only),
        _ => Err(LayoutError::InconsistentDrive),
    }
}
