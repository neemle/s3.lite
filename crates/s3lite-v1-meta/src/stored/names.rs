//! The names of the data the versions of a stored record hold on a drive. The header says what a version is: a delete
//! marker is not read, any other body has to decode. The names are taken from that one reading of the body, so what
//! cannot be read is an error and never a name that is missing.
use s3lite_msgp as msgp;
use s3lite_stored_model::{DataDirId, DataDirectory, MetadataError, StoredRecord, StoredVersion, VersionId};

use super::values::{identifier, scalar};
use super::{DELETE_MARKER, LEGACY, OBJECT, refused};
use crate::body::{self, Value, get};
use crate::rules::inline::{data_dir_key, id_key};

fn object(object: &Value) -> [String; 2] {
    let data_dir = identifier(object, body::OBJECT_FIELDS, "DDir");
    let data_dir = data_dir_key(&DataDirectory::Id(DataDirId(data_dir)));
    let id = id_key(VersionId(identifier(object, body::OBJECT_FIELDS, "ID")));
    [data_dir, id].map(|name| String::from_utf8_lossy(&name).into_owned())
}

/// The data directory a version of the first form names; empty when it names none.
fn first_form(form: &Value) -> Result<String, MetadataError> {
    let value = scalar(form, body::FIRST_FORM, "DataDir");
    if value.is_empty() {
        return Ok(String::new());
    }
    let read = msgp::read_string_bytes(value).map(|(text, _)| text);
    read.map_err(refused)
}

/// The record of the given name; nil and absent are the same.
fn record_of<'value>(version: &'value Value, name: &str, what: &str) -> Result<&'value Value, MetadataError> {
    let missing = || MetadataError::Refused(format!("obj.{what} unexpectedly nil"));
    get(version, body::VERSION, name).ok_or_else(missing)
}

fn held(version: &StoredVersion, section: &str, names: &mut Vec<String>) -> Result<(), MetadataError> {
    let (body, _) = body::read(&version.body, section, None).map_err(refused)?;
    match version.header.kind {
        OBJECT => names.extend(object(record_of(&body, "V2Obj", "ObjectV2")?)),
        LEGACY => return first_form(record_of(&body, "V1Obj", "ObjectV1")?).map(|name| names.push(name)),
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
