//! The version a read asks for, as the `FileInfo` the server answers with: the walk of its reader over the versions,
//! which stops at the version asked for, its errors, and the inline data of that version.
use std::panic::{AssertUnwindSafe, catch_unwind};

use anyhow::{Error, Result, anyhow};
use s3lite_msgp as msgp;
use s3lite_stored_model::{MetadataError, StoredHeader, StoredRecord};
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, StorageError, get_file_info, is_xl2_v1_format, requested_version_bytes,
};
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;

use super::{FREE_VERSION, block, counted, header, indexed, inline, loaded, older, project};
use crate::body;
use crate::naming::V1Naming;

/// The versions of a record before the index are read as bodies of this form.
const OLDER_BODIES: u8 = 1;

/// The walk over the versions, newest first, looking for the version asked for.
struct Scan<'request> {
    request: &'request FileInfoRequest<'request>,
    id: [u8; 16],
    found: bool,
    is_latest: bool,
    successor_ns: i64,
    listed: isize,
    wants_free: bool,
    free: Option<FileInfo>,
    info: FileInfo,
}

impl<'request> Scan<'request> {
    fn new(request: &'request FileInfoRequest<'request>, id: [u8; 16], versions: usize, wants_free: bool) -> Self {
        Self {
            request,
            id,
            found: false,
            is_latest: true,
            successor_ns: 0,
            listed: versions as isize,
            wants_free,
            free: None,
            info: FileInfo::default(),
        }
    }

    /// Whether this is the version to read.
    fn visit(&mut self, header: &StoredHeader) -> bool {
        // a free version is not counted and is only found by its identifier
        if header.flags & FREE_VERSION != 0 {
            self.listed -= 1;
            if header.id != self.id {
                return false;
            }
        }
        if self.found {
            return false;
        }
        if !self.request.version_id.is_empty() && self.id != header.id {
            self.is_latest = false;
            self.successor_ns = header.modified_ns;
            return false;
        }
        self.found = true;
        true
    }

    fn take(&mut self, mut info: FileInfo) {
        info.is_latest = self.is_latest;
        if self.successor_ns != 0 {
            info.successor_mod_time = project::time(self.successor_ns);
        }
        self.info = info;
    }

    fn missing(&self) -> Error {
        if self.request.version_id.is_empty() {
            StorageError::FileNotFound.into()
        } else {
            StorageError::FileVersionNotFound.into()
        }
    }

    fn answer(mut self) -> FileInfo {
        self.info.num_versions = self.listed;
        self.info
    }
}

pub(crate) fn failed(error: MetadataError) -> Error {
    match error {
        MetadataError::Damaged => StorageError::FileCorrupt.into(),
        other => anyhow!(other.to_string()),
    }
}

fn version_info(naming: &V1Naming, bodies: u8, record: &[u8], request: &FileInfoRequest<'_>) -> Result<FileInfo> {
    let (mut version, _) = body::read(record, naming.legacy_section(), None)?;
    loaded::normalised(naming, bodies, &mut version);
    loaded::rekey(&mut version, |key| naming.read_spelling(key));
    project::version(&version, bodies, record, request)
}

/// The versions the walk looks at, newest first: each with its header and its body.
type Entry<'record> = Result<(StoredHeader, &'record [u8])>;

/// The versions of a read, one by one: a version behind the one asked for is read only as far as its header.
fn walk<'record>(
    naming: &V1Naming,
    bodies: u8,
    entries: &mut dyn Iterator<Item = Entry<'record>>,
    scan: &mut Scan<'_>,
) -> Result<()> {
    for entry in entries {
        let (head, record) = entry?;
        if scan.wants_free && scan.free.is_none() && head.flags & FREE_VERSION != 0 {
            scan.free = free_version(naming, bodies, record, scan.request);
        }
        if scan.visit(&head) {
            scan.take(version_info(naming, bodies, record, scan.request)?);
        }
    }
    Ok(())
}

/// The next version of an index.
fn entry<'record>(rest: &mut &'record [u8], form: u8) -> Entry<'record> {
    let (head, after_head) = msgp::read_bytes_zc(rest)?;
    let (record, after) = msgp::read_bytes_zc(after_head)?;
    *rest = after;
    Ok((header::decode(head, form)?, record))
}

/// The answer for a record that holds no version.
fn nothing(request: &FileInfoRequest<'_>) -> FileInfo {
    FileInfo {
        volume: request.volume.to_string(),
        name: request.path.to_string(),
        version_id: request.version_id.to_string(),
        deleted: true,
        is_latest: true,
        mod_time: TIME_SENTINEL1970.clone(),
        ..Default::default()
    }
}

fn of_index(naming: &V1Naming, metadata: &[u8], request: &FileInfoRequest<'_>) -> Result<FileInfo> {
    let id = requested_version_bytes(request.version_id)?;
    let (headers, bodies, count, rest) = counted(metadata).map_err(failed)?;
    let mut scan = Scan::new(request, id, count, false);
    let mut entries = (0..count).scan(rest, |rest, _| Some(entry(rest, headers)));
    let walked = walk(naming, bodies, &mut entries, &mut scan);
    // the server takes this error, wherever it comes from, for a record without versions
    match conclude(scan, walked) {
        Err(error) if error.to_string() == StorageError::FileNotFound.to_string() => Ok(nothing(request)),
        read => read,
    }
}

/// The latest free version, for a read that asks for free versions; one that cannot be read is passed over.
fn free_version(naming: &V1Naming, bodies: u8, record: &[u8], request: &FileInfoRequest<'_>) -> Option<FileInfo> {
    let latest = |mut found: FileInfo| {
        found.is_latest = true;
        found
    };
    version_info(naming, bodies, record, request).ok().map(latest)
}

/// The version that was found, else the free version a read asks for, else the error of a version that is not there.
fn conclude(mut scan: Scan<'_>, walked: Result<()>) -> Result<FileInfo> {
    if scan.found {
        return walked.map(|()| scan.answer());
    }
    let free = scan.free.take().filter(|_| scan.request.version_id.is_empty());
    free.ok_or_else(|| scan.missing())
}

fn of_older(naming: &V1Naming, stored: &StoredRecord, request: &FileInfoRequest<'_>) -> Result<FileInfo> {
    let id = requested_version_bytes(request.version_id)?;
    let mut scan = Scan::new(request, id, stored.versions.len(), request.incl_free_vers);
    let versions = stored.versions.iter();
    let mut entries = versions.map(|version| -> Entry<'_> { Ok((version.header, version.body.as_slice())) });
    let walked = walk(naming, OLDER_BODIES, &mut entries, &mut scan);
    conclude(scan, walked)
}

fn with_data(mut info: FileInfo, section: &[u8]) -> FileInfo {
    let id = if info.version_id.is_empty() {
        NULL_VERSION_ID
    } else {
        &info.version_id
    };
    let by_id = inline::find(section, id.as_bytes()).filter(|shard| !shard.is_empty());
    // some records name the data by its directory
    let found = by_id.or_else(|| inline::find(section, info.data_dir.as_bytes()));
    info.data = found.map(<[u8]>::to_vec);
    info
}

/// A record with the signature of the current format.
fn current(naming: &V1Naming, record: &[u8], request: &FileInfoRequest<'_>, data: bool) -> Result<FileInfo> {
    let (info, section) = if let Some(rest) = indexed(record) {
        let (metadata, section) = block(rest).map_err(failed)?;
        (of_index(naming, metadata, request)?, inline::loaded(section))
    } else {
        let stored = older::read(naming, record).map_err(failed)?;
        if stored.versions.is_empty() {
            return Ok(nothing(request));
        }
        (of_older(naming, &stored, request)?, stored.inline)
    };
    Ok(if data { with_data(info, &section) } else { info })
}

/// A record is untrusted: one that makes its reader panic is a corrupt file, as for the server.
pub(crate) fn guarded(read: &dyn Fn() -> Result<FileInfo>) -> Result<FileInfo> {
    unwound(read)
}

/// Any answer of a reader of untrusted records: a panic is a corrupt file.
pub(crate) fn unwound<T>(read: &dyn Fn() -> Result<T>) -> Result<T> {
    match catch_unwind(AssertUnwindSafe(read)) {
        Ok(found) => found,
        Err(_) => Err(StorageError::FileCorrupt.into()),
    }
}

pub(crate) fn file_info(
    naming: &V1Naming,
    record: &[u8],
    request: &FileInfoRequest<'_>,
    data: bool,
) -> Result<FileInfo> {
    guarded(&|| {
        if is_xl2_v1_format(record) {
            return current(naming, record, request, data);
        }
        // the oldest form is a document of its own, read by its reader
        let options = FileInfoOpts {
            incl_free_versions: request.incl_free_vers,
            data,
        };
        get_file_info(record, request.volume, request.path, request.version_id, options)
    })
}
