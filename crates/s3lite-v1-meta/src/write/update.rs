use s3lite_kernel::domain::kernel::metaprefix::{has_internal_prefix_longer, to_logical};
use s3lite_msgp::wire_string_to_bytes;
use s3lite_stored_model::{Journal, MetadataError, ObjectVersion, Version, VersionId, VersionKind};
use s3lite_types::cmd::{FileInfo, StorageError};
use s3lite_types::domain::types::typed_errors::RequestError;

use super::entries::put;
use super::{failure, identifier};
use crate::format::V1MetadataFormat;
use crate::rules::order;

/// The metadata of `info` set on the object, over what it holds; a new modification time replaces the old one.
fn apply(object: &mut ObjectVersion, info: &FileInfo) {
    for (key, value) in &info.metadata {
        if has_internal_prefix_longer(key) {
            put(&mut object.system, to_logical(key).into_owned().into_bytes(), wire_string_to_bytes(value).into_owned());
        } else {
            put(&mut object.user, key.clone().into_bytes(), value.clone().into_bytes());
        }
    }
    if !info.mod_time.is_zero() {
        object.modified_ns = info.mod_time.unix_nanos();
    }
}

pub(super) fn update(format: &V1MetadataFormat, journal: &mut Journal, info: &FileInfo) -> anyhow::Result<()> {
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
    order::put(journal, entry, format.max_versions).map_err(failure)
}
