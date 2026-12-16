//! The drive format record: one JSON object, identity of the drive and of the drives of its pool.

use s3lite_stored_model::{DriveFormat, DriveId, DrivePosition, LayoutError};
use serde::{Deserialize, Serialize};

/// A member that is missing reads as empty; `null` is refused for every member.
#[derive(Serialize, Deserialize)]
#[serde(rename = "formatMetaV1")]
struct Meta {
    #[serde(default)]
    version: String,
    #[serde(default)]
    format: String,
    #[serde(default)]
    id: String,
}

/// Also read from an array of its members in the order declared here, trailing ones left out.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename = "formatErasureV2_Erasure")]
struct Pool {
    #[serde(default)]
    version: String,
    #[serde(default)]
    this: String,
    #[serde(default)]
    sets: Vec<Vec<String>>,
    #[serde(rename = "distributionAlgo", default)]
    distribution: String,
}

/// The record itself must be an object. The type names are part of what a refusal says.
#[derive(Serialize, Deserialize)]
#[serde(rename = "formatErasureV3")]
struct Record {
    #[serde(flatten)]
    meta: Meta,
    #[serde(rename = "xl", default)]
    pool: Pool,
}

#[derive(Default, Deserialize)]
#[serde(rename = "diskFormatErasure")]
struct IdentityPool {
    #[serde(default)]
    this: String,
    #[serde(default)]
    sets: Vec<Vec<String>>,
    #[serde(rename = "distributionAlgo", default)]
    distribution: String,
}

#[derive(Deserialize)]
#[serde(rename = "diskFormat")]
struct Identity {
    #[serde(rename = "xl", default)]
    pool: IdentityPool,
}

fn drive_sets(sets: Vec<Vec<String>>) -> Vec<Vec<DriveId>> {
    let set = |members: Vec<String>| members.into_iter().map(DriveId).collect();
    sets.into_iter().map(set).collect()
}

/// Unknown members are passed over, but the whole record has to hold values: a number out of range or half a
/// surrogate pair anywhere makes it no record.
pub(crate) fn decode(record: &[u8]) -> Result<DriveFormat, LayoutError> {
    let read: Record = serde_json::from_slice(record).map_err(|refused| {
        let cut_short = refused.is_eof();
        let why = if cut_short {
            "unexpected end of JSON input".to_string()
        } else {
            refused.to_string()
        };
        LayoutError::UnreadableRecord(why)
    })?;
    Ok(DriveFormat {
        version: read.meta.version,
        backend: read.meta.format,
        deployment: read.meta.id,
        layout_version: read.pool.version,
        this: DriveId(read.pool.this),
        sets: drive_sets(read.pool.sets),
        distribution: read.pool.distribution,
    })
}

pub(crate) fn decode_identity(record: &[u8]) -> Result<DriveFormat, LayoutError> {
    let read: Identity =
        serde_json::from_slice(record).map_err(|refused| LayoutError::UnreadableRecord(refused.to_string()))?;
    Ok(DriveFormat {
        this: DriveId(read.pool.this),
        sets: drive_sets(read.pool.sets),
        distribution: read.pool.distribution,
        ..DriveFormat::default()
    })
}

pub(crate) fn encode(format: &DriveFormat) -> Vec<u8> {
    let set = |members: &Vec<DriveId>| members.iter().map(|id| id.0.clone()).collect();
    let meta = Meta {
        version: format.version.clone(),
        format: format.backend.clone(),
        id: format.deployment.clone(),
    };
    let pool = Pool {
        version: format.layout_version.clone(),
        this: format.this.0.clone(),
        sets: format.sets.iter().map(set).collect(),
        distribution: format.distribution.clone(),
    };
    // strings and vectors of them always serialize
    let text = serde_json::to_string(&Record { meta, pool }).unwrap_or_default();
    escaped(&text)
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
    if format.this.0.is_empty() {
        return Err(LayoutError::NoDriveIdentity);
    }
    if format.this.0 == DriveId::OFFLINE {
        return Err(LayoutError::OfflineDrive);
    }
    let looked_at = format.sets.first().map_or(0, Vec::len);
    let in_set = |(set, members): (usize, &Vec<DriveId>)| {
        let drive = members.iter().take(looked_at).position(|id| *id == format.this)?;
        Some(DrivePosition { set, drive })
    };
    let found = format.sets.iter().enumerate().find_map(in_set);
    found.ok_or(LayoutError::UnlistedDrive)
}
