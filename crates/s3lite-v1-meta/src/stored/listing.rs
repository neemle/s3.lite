//! The versions of a record listed as the server lists them: newest first, each body read over the one before it,
//! because the server's lister keeps one version value for the whole listing.
use std::panic::{AssertUnwindSafe, catch_unwind};

use anyhow::Result;
use s3lite_msgp as msgp;
use s3lite_ports::ports::metadata::VersionsFailure;
use s3lite_stored_model::StoredRecord;
use s3lite_types::cmd::{
    ChecksumAlgo, ErasureAlgo, FileInfo, FileInfoRequest, FileInfoVersions, StorageError, XlMetaV2, is_xl2_v1_format,
};
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;

use super::read::{failed, unwound};
use super::values::{number, unsigned};
use super::{DELETE_MARKER, LEGACY, OBJECT, block, counted, indexed, loaded, project, read_bodied};
use crate::body::{self, OBJECT_FIELDS, Value, get};
use crate::naming::V1Naming;

/// The versions of one record, read one after the other.
struct Lister<'naming> {
    naming: &'naming V1Naming,
    bodies: u8,
    previous: Option<Value>,
}

impl Lister<'_> {
    /// The next body, read over the one before it.
    fn read(&mut self, record: &[u8]) -> Result<Value> {
        let (mut version, _) = body::read(record, self.naming.legacy_section(), self.previous.take())?;
        loaded::normalised(self.naming, self.bodies, &mut version);
        loaded::rekey(&mut version, |key| self.naming.read_spelling(key));
        self.previous = Some(version.clone());
        Ok(version)
    }

    /// A version of the first form is read by the reader of the older forms, from what the bodies before it left.
    fn restated(&self, version: &Value) -> Vec<u8> {
        let shape = body::Shape::Record(body::VERSION);
        body::append(Vec::new(), shape, Some(version), self.naming.legacy_section())
    }

    /// The `FileInfo` of the version; `strict` refuses what the server's check of a version refuses first.
    fn info(&self, version: &Value, request: &FileInfoRequest<'_>, strict: bool) -> Result<FileInfo> {
        let kind = unsigned(version, body::VERSION, "Type") as u8;
        if strict && kind != LEGACY && !sound(version, kind) {
            return Err(StorageError::FileCorrupt.into());
        }
        let record = if kind == LEGACY { self.restated(version) } else { Vec::new() };
        project::version(version, self.bodies, &record, request)
    }
}

/// Whether the server takes the version for valid, which it asks of the versions of an indexed record.
fn sound(version: &Value, kind: u8) -> bool {
    match kind {
        OBJECT => get(version, body::VERSION, "V2Obj").is_some_and(|object| {
            let count = |name| number(object, OBJECT_FIELDS, name) as usize;
            let (data, parity) = (count("EcM"), count("EcN"));
            ErasureAlgo(unsigned(object, OBJECT_FIELDS, "EcAlgo") as u8).valid()
                && ChecksumAlgo(unsigned(object, OBJECT_FIELDS, "CSumAlgo") as u8).valid()
                && data >= parity
                && data > 0
                && number(object, OBJECT_FIELDS, "MTime") > 0
        }),
        DELETE_MARKER => get(version, body::VERSION, "DelObj")
            .is_some_and(|marker| number(marker, body::MARKER, "MTime") > 0),
        _ => false,
    }
}

fn request<'a>(volume: &'a str, path: &'a str, all_parts: bool) -> FileInfoRequest<'a> {
    FileInfoRequest {
        volume,
        path,
        version_id: "",
        incl_free_vers: false,
        all_parts,
    }
}

/// The versions of the metadata block of an indexed record, whose headers the lister does not look at.
fn in_block(naming: &V1Naming, metadata: &[u8], request: &FileInfoRequest<'_>) -> Result<Vec<FileInfo>> {
    let (_, bodies, count, mut rest) = counted(metadata).map_err(failed)?;
    let mut lister = Lister {
        naming,
        bodies,
        previous: None,
    };
    let mut found: Vec<FileInfo> = Vec::with_capacity(count);
    for _ in 0..count {
        let (_, after_header) = msgp::read_bytes_zc(rest)?;
        let (record, after) = msgp::read_bytes_zc(after_header)?;
        rest = after;
        let version = lister.read(record)?;
        let mut info = lister.info(&version, request, true)?;
        info.is_latest = found.is_empty();
        info.num_versions = count as isize;
        if let Some(newer) = found.last() {
            info.successor_mod_time = newer.mod_time.clone();
        }
        found.push(info);
    }
    Ok(found)
}

/// The versions of a record as loaded: the lister of the loaded record, which does not check the versions.
fn of_stored(naming: &V1Naming, stored: &StoredRecord, bodies: u8, request: &FileInfoRequest<'_>) -> Result<Vec<FileInfo>> {
    let mut lister = Lister {
        naming,
        bodies,
        previous: None,
    };
    let mut found: Vec<FileInfo> = Vec::with_capacity(stored.versions.len());
    for stored_version in &stored.versions {
        let version = lister.read(&stored_version.body)?;
        found.push(lister.info(&version, request, false)?);
    }
    let count = found.len() as isize;
    for at in 0..found.len() {
        found[at].num_versions = count;
        if at > 0 {
            found[at].successor_mod_time = found[at - 1].mod_time.clone();
        }
    }
    if let Some(first) = found.first_mut() {
        first.is_latest = true;
    }
    Ok(found)
}

/// A record that is no container of versions is a document of its own, loaded and listed by the reader of it.
fn document(record: &[u8], request: &FileInfoRequest<'_>) -> Result<Vec<FileInfo>, VersionsFailure> {
    let mut loaded = XlMetaV2::default();
    loaded.load_or_convert(record).map_err(VersionsFailure::Load)?;
    loaded
        .list_versions(request.volume, request.path, request.all_parts)
        .map_err(VersionsFailure::List)
}

/// A reader of a document that panics has met a corrupt file.
pub(crate) fn unwound_document(
    run: &dyn Fn() -> Result<Vec<FileInfo>, VersionsFailure>,
) -> Result<Vec<FileInfo>, VersionsFailure> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err(VersionsFailure::List(StorageError::FileCorrupt.into())))
}

/// The versions of a record, loaded and listed as the server does it.
pub(crate) fn listed(
    naming: &V1Naming,
    record: &[u8],
    volume: &str,
    path: &str,
    all_parts: bool,
) -> Result<Vec<FileInfo>, VersionsFailure> {
    let request = request(volume, path, all_parts);
    if !is_xl2_v1_format(record) {
        return unwound_document(&|| document(record, &request));
    }
    let (stored, bodies) = read_bodied(naming, record).map_err(|error| VersionsFailure::Load(failed(error)))?;
    unwound(&|| of_stored(naming, &stored, bodies, &request)).map_err(VersionsFailure::List)
}

/// The versions of the record as the server's lister of a metadata buffer answers, an empty record as one marker.
pub(crate) fn all_versions(
    naming: &V1Naming,
    record: &[u8],
    volume: &str,
    path: &str,
    all_parts: bool,
) -> Result<FileInfoVersions> {
    unwound(&|| {
        let found = match indexed(record) {
            Some(rest) => {
                let (metadata, _) = block(rest).map_err(failed)?;
                in_block(naming, metadata, &request(volume, path, all_parts))?
            }
            None => listed(naming, record, volume, path, all_parts).map_err(VersionsFailure::into_error)?,
        };
        Ok(versions_of(volume, path, found))
    })
}

fn versions_of(volume: &str, path: &str, mut found: Vec<FileInfo>) -> FileInfoVersions {
    if found.is_empty() {
        found.push(FileInfo {
            volume: volume.to_string(),
            name: path.to_string(),
            deleted: true,
            is_latest: true,
            mod_time: TIME_SENTINEL1970.clone(),
            ..Default::default()
        });
    }
    FileInfoVersions {
        volume: volume.to_string(),
        name: path.to_string(),
        latest_mod_time: found[0].mod_time.clone(),
        versions: found,
        ..Default::default()
    }
}

/// The versions with the free versions of tiered data apart, or among them when `incl_free_versions`. A free version is
/// not a version of the object: the latest version, and the successor of each other one, are among the rest.
pub(crate) fn file_info_versions(
    naming: &V1Naming,
    record: &[u8],
    volume: &str,
    path: &str,
    incl_free_versions: bool,
) -> Result<FileInfoVersions> {
    let mut all = all_versions(naming, record, volume, path, true)?;
    if incl_free_versions {
        let count = all.versions.iter().filter(|info| !info.tier_free_version()).count();
        all.versions.iter_mut().for_each(|info| info.num_versions = count as isize);
        return Ok(all);
    }
    let (free, mut kept): (Vec<FileInfo>, Vec<FileInfo>) = all.versions.into_iter().partition(FileInfo::tier_free_version);
    let count = kept.len() as isize;
    for at in 0..kept.len() {
        kept[at].num_versions = count;
        kept[at].is_latest = at == 0;
        kept[at].successor_mod_time = if at > 0 {
            kept[at - 1].mod_time.clone()
        } else {
            Default::default()
        };
    }
    if let Some(first) = kept.first() {
        all.latest_mod_time = first.mod_time.clone();
    }
    all.versions = kept;
    all.free_versions = free;
    Ok(all)
}
