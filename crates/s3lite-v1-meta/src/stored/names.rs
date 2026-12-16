//! The names of the data the versions of a stored record hold on a drive. The header says what a version is: a delete
//! marker is not read, any other body has to decode.
use s3lite_msgp as msgp;
use s3lite_stored_model::{DataDirId, DataDirectory, MetadataError, StoredRecord, StoredVersion, VersionId};

use super::{DELETE_MARKER, OBJECT, refused};
use crate::body;
use crate::rules::inline::{data_dir_key, id_key};
use crate::wire::fields::Fields;

const LEGACY: u8 = 3;
const RECORDS: [&str; 2] = ["V1Obj", "V2Obj"];

/// The map of a record the body holds; an absent one and nil are the same.
fn record_of<'body>(fields: &Fields<'body, 2>, at: usize) -> Option<&'body [u8]> {
    let found = fields.optional(at).map(|cursor| cursor.rest());
    found.filter(|value| !msgp::is_nil(value))
}

fn identifier(map: &Fields<'_, 2>, at: usize) -> [u8; 16] {
    let mut id = [0; 16];
    if let Some(value) = map.optional(at) {
        // the body was checked: what is there is an identifier
        let _ = msgp::read_exact_bytes(value.rest(), &mut id);
    }
    id
}

fn object(map: &[u8]) -> [String; 2] {
    let fields = Fields::leading(map, &["DDir", "ID"]);
    let data_dir = data_dir_key(&DataDirectory::Id(DataDirId(identifier(&fields, 0))));
    let id = id_key(VersionId(identifier(&fields, 1)));
    [data_dir, id].map(|name| String::from_utf8_lossy(&name).into_owned())
}

fn first_form(map: &[u8]) -> String {
    let fields = Fields::leading(map, &["DataDir"]);
    let text = fields
        .optional(0)
        .and_then(|value| msgp::read_string_bytes(value.rest()).ok());
    text.map(|(text, _)| text).unwrap_or_default()
}

fn held(version: &StoredVersion, section: &str, names: &mut Vec<String>) -> Result<(), MetadataError> {
    body::check(&version.body, section).map_err(refused)?;
    let fields = Fields::leading(&version.body, &RECORDS);
    let missing = |what: &str| MetadataError::Refused(format!("obj.{what} unexpectedly nil"));
    match version.header.kind {
        OBJECT => names.extend(object(record_of(&fields, 1).ok_or_else(|| missing("ObjectV2"))?)),
        LEGACY => names.push(first_form(record_of(&fields, 0).ok_or_else(|| missing("ObjectV1"))?)),
        _ => {}
    }
    Ok(())
}

pub(crate) fn of(record: &StoredRecord, section: &str) -> Result<Vec<String>, MetadataError> {
    let mut names = Vec::new();
    let read = record
        .versions
        .iter()
        .filter(|version| version.header.kind != DELETE_MARKER);
    for version in read {
        held(version, section, &mut names)?;
    }
    Ok(names)
}
