//! The `FileInfo` of a version: what the server answers with for the values it holds.
use std::collections::HashMap;

use anyhow::{Error, Result};
use s3lite_http::internal::http as headers;
use s3lite_kernel::domain::kernel::metaprefix::{has_internal_prefix, has_internal_prefix_longer, to_logical};
use s3lite_msgp::wire_string_from_bytes;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{
    ErasureAlgo, ErasureInfo, FileInfo, FileInfoRequest, META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS,
    META_TIER_VERSION_ID, ObjectPartInfo, StorageError, XlMetaV2Version,
};
use s3lite_types::reloc::erasure::{TIER_FV_MARKER, TIER_FVID, parse_internal_replication_state};
use s3lite_types::reloc::misc::get_internal_replication_state;
use s3lite_types::reloc::replication::equals;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

use super::values::{encoded, entries, identifier, integer, items, number, payload, unsigned};
use super::{DELETE_MARKER, LEGACY, OBJECT};
use crate::body::{self, Field, OBJECT_FIELDS, Value, get};

const STANDARD: &str = "STANDARD";

type System = Vec<(String, Vec<u8>)>;

pub(super) fn time(nanoseconds: i64) -> Timestamp {
    Timestamp(chrono::DateTime::from_timestamp_nanos(nanoseconds))
}

/// The text of an identifier; none for the zero one.
fn version_id(id: [u8; 16]) -> String {
    if id == [0; 16] { String::new() } else { uuid_text(id) }
}

fn uuid_text(id: [u8; 16]) -> String {
    let key = crate::rules::inline::data_dir_key(&s3lite_stored_model::DataDirectory::Id(
        s3lite_stored_model::DataDirId(id),
    ));
    String::from_utf8_lossy(&key).into_owned()
}

fn pairs(record: &Value, fields: &[Field], name: &str) -> System {
    let found = entries(record, fields, name).into_iter();
    found
        .map(|(key, value)| (wire_string_from_bytes(&key), value))
        .collect()
}

/// The value under the internal key `key`: spelled exactly so, else under the first alias of it.
fn system_value<'system>(system: &'system System, key: &str) -> Option<&'system Vec<u8>> {
    let exact = system.iter().find(|(stored, _)| stored == key);
    let found = exact.or_else(|| system.iter().find(|(stored, _)| to_logical(stored) == key));
    found.map(|(_, value)| value)
}

fn reserved(name: &str) -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{name}")
}

/// The entry of a column the server indexes: a column shorter than the parts ends its read in a panic, as this does.
fn column(values: &[Value], at: usize) -> i64 {
    integer(encoded(Some(&values[at])))
}

/// The entry of a column that has one for every part; nothing otherwise.
fn optional(values: &[Value], at: usize, parts: usize) -> Vec<u8> {
    let found = values.get(at).filter(|_| values.len() == parts);
    found.map(payload).unwrap_or_default()
}

fn parts(object: &Value) -> Vec<ObjectPartInfo> {
    let column_of = |name| items(object, OBJECT_FIELDS, name);
    let numbers = column_of("PartNums");
    let (sizes, client_sizes) = (column_of("PartSizes"), column_of("PartASizes"));
    let (tags, indexes) = (column_of("PartETags"), column_of("PartIdx"));
    let part = |(at, number): (usize, &Value)| ObjectPartInfo {
        number: integer(encoded(Some(number))) as usize,
        size: column(sizes, at),
        e_tag: wire_string_from_bytes(&optional(tags, at, numbers.len())),
        actual_size: column(client_sizes, at),
        index: optional(indexes, at, numbers.len()),
        ..Default::default()
    };
    numbers.iter().enumerate().map(part).collect()
}

fn erasure(object: &Value) -> ErasureInfo {
    let count = |name| number(object, OBJECT_FIELDS, name) as usize;
    let distribution = items(object, OBJECT_FIELDS, "EcDist").iter();
    ErasureInfo {
        algorithm: ErasureAlgo(unsigned(object, OBJECT_FIELDS, "EcAlgo") as u8).string(),
        index: count("EcIndex"),
        block_size: number(object, OBJECT_FIELDS, "EcBSize"),
        data_blocks: count("EcM"),
        parity_blocks: count("EcN"),
        distribution: distribution
            .map(|shard| integer(encoded(Some(shard))) as usize)
            .collect(),
        ..Default::default()
    }
}

fn user_metadata(object: &Value, metadata: &mut HashMap<String, String>) {
    let unencrypted = [
        headers::AMZ_META_UNENCRYPTED_CONTENT_LENGTH,
        headers::AMZ_META_UNENCRYPTED_CONTENT_MD5,
    ];
    for (key, value) in pairs(object, OBJECT_FIELDS, "MetaUsr") {
        let value = wire_string_from_bytes(&value);
        let standard = equals(&key, &["x-amz-storage-class"]) && value == STANDARD;
        if !equals(&key, &unencrypted) && !standard {
            metadata.insert(key, value);
        }
    }
}

/// The keys that only say how to make a free version are no metadata of the version.
fn bookkeeping(key: &str) -> bool {
    let logical = to_logical(key);
    let named = *logical == reserved(TIER_FVID) || *logical == reserved(TIER_FV_MARKER);
    has_internal_prefix_longer(key) && named
}

fn system_metadata(system: &System, metadata: &mut HashMap<String, String>) {
    for (key, value) in system {
        let standard = equals(key, &["x-amz-storage-class"]) && String::from_utf8_lossy(value) == STANDARD;
        if bookkeeping(key) || standard || !has_internal_prefix(key) {
            continue;
        }
        metadata.insert(to_logical(key).into_owned(), wire_string_from_bytes(value));
    }
}

fn replication(info: &mut FileInfo) {
    info.replication_state = parse_internal_replication_state(&info.metadata);
    info.deleted = !info.version_purge_status().empty();
    let status = info.replication_state.composite_replication_status().to_string();
    if !status.is_empty() {
        let key = headers::AMZ_BUCKET_REPLICATION_STATUS.to_string();
        info.metadata.insert(key, status);
    }
}

/// Where a version that left for a tier is found there.
fn tier(system: &System, info: &mut FileInfo) {
    let fields = [
        (META_TIER_OBJ_NAME.as_str(), &mut info.transitioned_obj_name),
        (META_TIER_VERSION_ID.as_str(), &mut info.transition_version_id),
        (META_TIER_NAME.as_str(), &mut info.transition_tier),
    ];
    for (key, field) in fields {
        if let Some(value) = system_value(system, key) {
            *field = String::from_utf8_lossy(value).to_string();
        }
    }
}

fn transition(system: &System, info: &mut FileInfo) {
    if let Some(status) = system_value(system, META_TIER_STATUS.as_str()) {
        info.transition_status = String::from_utf8_lossy(status).to_string();
    }
    tier(system, info);
    let checksum = system_value(system, &reserved("crc"));
    info.checksum = checksum.filter(|found| !found.is_empty()).cloned();
}

fn object(object: &Value, request: &FileInfoRequest<'_>) -> Result<FileInfo> {
    let mut info = FileInfo {
        volume: request.volume.to_string(),
        name: request.path.to_string(),
        size: number(object, OBJECT_FIELDS, "Size"),
        mod_time: time(number(object, OBJECT_FIELDS, "MTime")),
        version_id: version_id(identifier(object, OBJECT_FIELDS, "ID")),
        data_dir: uuid_text(identifier(object, OBJECT_FIELDS, "DDir")),
        erasure: erasure(object),
        ..Default::default()
    };
    if request.all_parts {
        info.parts = parts(object);
    }
    let system = pairs(object, OBJECT_FIELDS, "MetaSys");
    user_metadata(object, &mut info.metadata);
    system_metadata(&system, &mut info.metadata);
    replication(&mut info);
    transition(&system, &mut info);
    info
}

fn marker(marker: &Value, request: &FileInfoRequest<'_>) -> FileInfo {
    let system = pairs(marker, body::MARKER, "MetaSys");
    let entries = system.iter();
    let logical: HashMap<String, Vec<u8>> = entries
        .map(|(key, value)| (to_logical(key).into_owned(), value.clone()))
        .collect();
    let texts = logical.iter();
    let mut info = FileInfo {
        volume: request.volume.to_string(),
        name: request.path.to_string(),
        mod_time: time(number(marker, body::MARKER, "MTime")),
        version_id: version_id(identifier(marker, body::MARKER, "ID")),
        deleted: true,
        metadata: texts
            .map(|(key, value)| (key.clone(), wire_string_from_bytes(value)))
            .collect(),
        replication_state: get_internal_replication_state(&logical),
        ..Default::default()
    };
    if system_value(&system, &reserved("free-version")).is_some() {
        info.set_tier_free_version();
        tier(&system, &mut info);
    }
    info
}

/// A version of the first form is older than the index and is answered by the reader of the older forms.
fn first_form(bodies: u8, record: &[u8], request: &FileInfoRequest<'_>) -> Result<FileInfo> {
    let mut version = XlMetaV2Version::default();
    let read = version.unmarshal_v(bodies, record).map(|_| ());
    read.and_then(|()| version.to_file_info(request.volume, request.path, request.all_parts))
}

/// The record of the given name; the server does not survive a version without the one its type asks for.
fn record_of<'value>(version: &'value Value, name: &str) -> &'value Value {
    get(version, body::VERSION, name).expect("a version holds the record its type names")
}

pub(super) fn version(version: &Value, bodies: u8, record: &[u8], request: &FileInfoRequest<'_>) -> Result<FileInfo> {
    let mut info = match unsigned(version, body::VERSION, "Type") as u8 {
        OBJECT => object(record_of(version, "V2Obj"), request),
        DELETE_MARKER => marker(record_of(version, "DelObj"), request),
        LEGACY => return first_form(bodies, record, request),
        _ => return Err(StorageError::FileNotFound.into()),
    };
    info.written_by_version = unsigned(version, body::VERSION, "v");
    Ok(info)
}
