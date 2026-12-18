use s3lite_kernel::domain::kernel::metaprefix::{has_internal_prefix_longer, to_logical};
use s3lite_msgp::wire_string_to_bytes;
use s3lite_stored_model::{Journal, MetadataError, ObjectVersion, Version, VersionId, VersionKind};
use s3lite_types::cmd::{FileInfo, StorageError};
use s3lite_types::domain::types::typed_errors::RequestError;

use super::entries::put_text;
use super::{failure, identifier};
use crate::format::V1MetadataFormat;
use crate::rules::order;

/// The metadata of `info` set on the object, over what it holds; a new modification time replaces the old one.
fn apply(object: &mut ObjectVersion, info: &FileInfo) {
    for (key, value) in &info.metadata {
        if has_internal_prefix_longer(key) {
            put_text(&mut object.system, &to_logical(key), wire_string_to_bytes(value).into_owned());
        } else {
            put_text(&mut object.user, key, wire_string_to_bytes(value).into_owned());
        }
    }
    if !info.mod_time.is_zero() {
        object.modified_ns = info.mod_time.unix_nanos();
    }
}

pub(crate) fn update(format: &V1MetadataFormat, journal: &mut Journal, info: &FileInfo) -> anyhow::Result<()> {
    let id = VersionId(identifier(&info.version_id)?);
    let Some(at) = journal.versions.iter().position(|entry| entry.listed.id == id) else {
        return Err(StorageError::FileVersionNotFound.into());
    };
    let found = &journal.versions[at];
    if found.listed.kind != VersionKind::Object {
        return Err(RequestError::MethodNotAllowed.into());
    }
    let mut object = match &found.version {
        Version::Object(object) => object.clone(),
        Version::Unreadable(unreadable) => return Err(failure(unreadable.reason.clone())),
        _ => return Err(failure(MetadataError::Corrupt("header"))),
    };
    apply(&mut object, info);
    let stamp = found.writer_stamp;
    let entry = format.sealer().rewrite(Version::Object(object), stamp).map_err(failure)?;
    // the version the header names is the one that is changed, whatever id its body carries
    order::put_at(journal, at, entry);
    Ok(())
}
