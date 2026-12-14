//! The drive tree below the root: system places, the files of an object directory and what an entry name says.

use crate::{keys, uuid_text};
use s3lite_stored_model::{DataDirId, LayoutError, ObjectFile, PartHome, StoredEntry, SystemPlace};

const RECORD: &str = "xl.meta";
const OLDEST_RECORD: &str = "xl.json";
const RECORD_BACKUP: &str = "xl.meta.bkp";
const CONVERTED_DATA: &str = "legacy";
const PART_PREFIX: &str = "part.";
const LAST_PART: u32 = 10_000;

/// The place below the system directory.
fn below_system(place: SystemPlace) -> String {
    let id = uuid_text::write;
    match place {
        SystemPlace::FormatRecord => "format.json".to_string(),
        SystemPlace::FormatStaging(staged) => id(staged),
        SystemPlace::Staging(staged) => format!("tmp/{}", id(staged)),
        SystemPlace::Trash => "tmp/.trash".to_string(),
        SystemPlace::TrashEntry(entry) => format!("tmp/.trash/{}", id(entry)),
        SystemPlace::OldStagingRoot => "tmp-old".to_string(),
        SystemPlace::OldStaging(old) => format!("tmp-old/{}", id(old)),
        SystemPlace::Multipart => "multipart".to_string(),
        SystemPlace::Config => "config".to_string(),
        SystemPlace::Buckets => "buckets".to_string(),
        SystemPlace::BatchJobs => "batch-jobs".to_string(),
        SystemPlace::PoolState => "pool.bin".to_string(),
        SystemPlace::HealProgress => "buckets/.healing.bin".to_string(),
        SystemPlace::PendingRepairs => "buckets/.heal/mrf/list.bin".to_string(),
    }
}

pub(crate) fn system_path(system_directory: &str, place: SystemPlace) -> String {
    format!("{system_directory}/{}", below_system(place))
}

fn part_name(number: u32) -> Result<String, LayoutError> {
    if !(1..=LAST_PART).contains(&number) {
        return Err(LayoutError::InvalidPartNumber);
    }
    Ok(format!("{PART_PREFIX}{number}"))
}

fn in_data_directory(data: DataDirId, name: &str) -> String {
    format!("{}/{name}", uuid_text::write(data.0))
}

fn below_object(file: ObjectFile) -> Result<String, LayoutError> {
    Ok(match file {
        ObjectFile::Record => RECORD.to_string(),
        ObjectFile::OldestRecord => OLDEST_RECORD.to_string(),
        ObjectFile::RecordBackup(data) => in_data_directory(data, RECORD_BACKUP),
        ObjectFile::Part(PartHome::DataDirectory(data), number) => in_data_directory(data, &part_name(number)?),
        ObjectFile::Part(PartHome::Converted, number) => format!("{CONVERTED_DATA}/{}", part_name(number)?),
        ObjectFile::Part(PartHome::Unconverted, number) => part_name(number)?,
        ObjectFile::PartRecord(data, number) => in_data_directory(data, &format!("{}.meta", part_name(number)?)),
    })
}

pub(crate) fn file_path(directory: &str, file: ObjectFile) -> Result<String, LayoutError> {
    keys::clean(directory)?;
    Ok(format!("{directory}/{}", below_object(file)?))
}

/// Of a part file or a part record, leading zeros allowed.
pub(crate) fn part_number(name: &str) -> Option<u32> {
    let numbered = name.strip_prefix(PART_PREFIX)?;
    let digits = numbered.strip_suffix(".meta").unwrap_or(numbered);
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|number| (1..=LAST_PART).contains(number))
}

pub(crate) fn entry(name: &str) -> StoredEntry {
    match name {
        RECORD => StoredEntry::Record,
        OLDEST_RECORD => StoredEntry::OldestRecord,
        RECORD_BACKUP => StoredEntry::DataFile,
        CONVERTED_DATA => StoredEntry::ConvertedData,
        _ if name.starts_with(PART_PREFIX) => StoredEntry::DataFile,
        _ if name.starts_with(".writable-check-") && name.ends_with(".tmp") => StoredEntry::ProbeFile,
        _ => uuid_entry(name),
    }
}

/// A data directory is found by its lower-case hyphenated name only; a cleanup removes any other spelling of one.
fn uuid_entry(name: &str) -> StoredEntry {
    if let Some(id) = uuid_text::read(name) {
        return StoredEntry::DataDirectory(DataDirId(id));
    }
    uuid_text::any_form(name).map_or(StoredEntry::Other, |_| StoredEntry::OtherUuidSpelling)
}
