//! What the completion tests share: the bodies of parts (with the checksum header a client sends), the calls that open an upload,
//! upload a part and complete it, and a rewrite of the metadata of an open upload on the drives.
use crate::drive_set::DriveSet;
use crate::prelude::Result;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_pools::{ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, PartRef, UploadRef};
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::BucketMetadataStore;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{CompletePart, FileInfo, ObjectInfo, PartInfo};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;sult;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_pools::{ErasureObjectsErasureMultipart1, ErasureObjectsErasureMultipart4, ErasureObjectsErasureMultipart5};
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, PartRef, UploadRef};
use s3lite_ports::ports::storage::{StorageAPI, StoragePath, VersionLoc};
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::BucketMetadataStore;
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{CompletePart, FileInfo, ObjectInfo, PartInfo};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::hash;
use s3lite_types::reloc::xl_consts::ReadOptions;
use std::sync::Arc;

pub const BUCKET: &str = "bkt";
pub const MIB: usize = 1 << 20;

/// The metadata keys with which an upload records the bucket and the key it was opened for.

pub fn pattern(length: usize, seed: u8) -> Vec<u8> {
    (0..length).map(|index| (index % 251) as u8 ^ seed).collect()
}

/// The checksum of the data, as a client computes it.
pub fn checksum_of(kind: hash::ChecksumType, data: &[u8]) -> hash::Checksum {
    hash::new_checksum_from_data(kind, data).expect("a checksum of a known type")
}

/// A body whose request carries the checksum header of the checksum (none when `checksum` is none).
pub fn body_carrying(data: &[u8], checksum: Option<&hash::Checksum>) -> PutObjReader {
    let size = data.len() as i64;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data.to_vec()))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size, actual_size: size, ..Default::default() }).expect("reader");
    if let Some(checksum) = checksum {
        let mut headers = http::HeaderMap::new();
        headers.insert(http::HeaderName::from_bytes(checksum.type_.key().as_bytes()).expect("header name"), checksum.encoded.parse().expect("header value"));
        reader.add_checksum_no_trailer(&headers, false).expect("the checksum header of the part");
    }
    new_put_obj_reader(Arc::new(reader))
}

pub async fn open_upload(set: &DriveSet, object: &str, options: ObjectOptions) -> String {
    set.set.new_multipart_upload(BUCKET, object, options).await.expect("new upload").upload_id
}

/// An upload as the object it is for and its id.
pub type UploadAt<'a> = (&'a str, &'a str);

pub async fn put_part(set: &DriveSet, (object, upload_id): UploadAt<'_>, number: i32, data: &[u8], checksum: Option<&hash::Checksum>) -> PartInfo {
    let part = PartRef { upload: UploadRef::new(BUCKET, object, upload_id), part_id: number };
    set.set.put_object_part(part, &mut body_carrying(data, checksum), ObjectOptions::default()).await.expect("part")
}

pub fn named(part: &PartInfo) -> CompletePart {
    CompletePart { part_number: part.part_number, e_tag: part.e_tag.clone(), ..Default::default() }
}

pub async fn complete(set: &DriveSet, object: &str, upload_id: &str, parts: &[CompletePart], options: ObjectOptions) -> Result<ObjectInfo> {
    set.set.complete_multipart_upload(UploadRef::new(BUCKET, object, upload_id), parts, options).await
}

/// The directories of the open uploads on a drive, as `<hash>/<upload>` below the multipart volume.
pub fn upload_candidates(set: &DriveSet, drive: usize) -> Vec<String> {
    let multipart = set.system_directory(drive).join("multipart");
    let mut found = Vec::new();
    for sha_dir in std::fs::read_dir(&multipart).into_iter().flatten().flatten() {
        for upload_dir in std::fs::read_dir(sha_dir.path()).into_iter().flatten().flatten() {
            found.push(format!("{}/{}", sha_dir.file_name().to_string_lossy(), upload_dir.file_name().to_string_lossy()));
        }
    }
    found.sort();
    found
}

/// Rewrites the metadata of every open upload on the given drives with the change, which is told the directory of the upload
/// (the other drives keep their metadata).
pub async fn rewrite_uploads(set: &DriveSet, drives: &[usize], change: impl Fn(&str, &mut FileInfo)) {
    let ctx = Ctx::background();
    let multipart = set.set.sys().multipart().to_string();
    for &drive in drives {
        for candidate in upload_candidates(set, drive) {
            let path = StoragePath::new(multipart.clone(), candidate.clone());
            let location = VersionLoc { origvolume: String::new(), path: path.clone(), version_id: String::new() };
            let mut file_info = set.drives[drive].read_version(&ctx, location, ReadOptions::default()).await.expect("the metadata of the upload");
            change(&candidate, &mut file_info);
            set.drives[drive].write_metadata(&ctx, String::new(), path, file_info).await.expect("rewritten metadata");
        }
    }
}

/// Whether the directory of an upload (`<hash>/<upload>`) is the one of the upload with this ID.
pub fn is_directory_of(candidate: &str, upload_id: &str) -> bool {
    use base64::Engine as _;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(upload_id).expect("an upload ID");
    let text = String::from_utf8(decoded).expect("text");
    let (_, upload_uuid) = text.split_once('.').expect("deployment and upload");
    candidate.ends_with(&format!("/{upload_uuid}"))
}
