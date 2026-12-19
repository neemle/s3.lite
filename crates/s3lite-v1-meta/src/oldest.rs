//! The oldest form of a record: the text of an `xl.json`, read as the journal of the one legacy version it describes.
use s3lite_stored_model::{Journal, MetadataError};
use s3lite_types::cmd::{LEGACY_DATA_DIR, XlMetaV1Object};

use crate::body;
use crate::rules::seal::Sealer;

const NULL_VERSION: &str = "null";

pub(crate) fn convert(sealer: &Sealer<'_>, text: &[u8], converted: bool) -> Result<Journal, MetadataError> {
    let mut object: XlMetaV1Object =
        serde_json::from_slice(text).map_err(|_| MetadataError::Corrupt("oldest form"))?;
    if !object.valid() {
        return Err(MetadataError::Corrupt("legacy object"));
    }
    object.version_id = NULL_VERSION.to_string();
    if converted {
        object.data_dir = LEGACY_DATA_DIR.to_string();
    }
    let section = object.encode_msg(Vec::new());
    let (version, writer_stamp) = body::decode(&body::legacy_body(&section))?;
    Ok(Journal {
        versions: vec![sealer.stamped(version, writer_stamp)],
        ..Journal::default()
    })
}

