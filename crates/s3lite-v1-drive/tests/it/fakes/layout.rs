use super::{Fuse, SYSTEM, hex};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{
    DataDirId, DeploymentId, DriveFormat, DriveId, DrivePosition, LayoutError, ObjectFile, PartHome, StoredEntry,
    StoredNames, SystemPlace,
};

fn unhex(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 {
        return None;
    }
    let mut id = [0; 16];
    for (at, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(id)
}

fn part(home: PartHome, number: u32) -> String {
    match home {
        PartHome::DataDirectory(data) => format!("dd-{}/part.{number}", hex(data.0)),
        PartHome::Converted => format!("legacy/part.{number}"),
        PartHome::Unconverted => format!("part.{number}"),
    }
}

fn file_name(file: ObjectFile) -> String {
    match file {
        ObjectFile::Record => "xl.meta".to_string(),
        ObjectFile::OldestRecord => "xl.json".to_string(),
        ObjectFile::RecordBackup(data) => format!("dd-{}/xl.meta.bkp", hex(data.0)),
        ObjectFile::Part(home, number) => part(home, number),
        ObjectFile::PartRecord(data, number) => format!("dd-{}/part.{number}.meta", hex(data.0)),
    }
}

fn system_name(place: SystemPlace) -> String {
    match place {
        SystemPlace::FormatRecord => "format.json".to_string(),
        SystemPlace::Staging(id) => format!("tmp/{}", hex(id)),
        SystemPlace::Trash => "tmp/.trash".to_string(),
        SystemPlace::TrashEntry(id) => format!("tmp/.trash/{}", hex(id)),
        SystemPlace::OldStagingRoot => "tmp-old".to_string(),
        SystemPlace::OldStaging(id) => format!("tmp-old/{}", hex(id)),
        SystemPlace::Multipart => "multipart".to_string(),
        SystemPlace::Config => "config".to_string(),
        SystemPlace::Buckets => "buckets".to_string(),
        SystemPlace::HealProgress => "buckets/.healing.bin".to_string(),
        _ => "other".to_string(),
    }
}

pub struct FakeLayout {
    fuse: Fuse,
    names: StoredNames,
}

impl FakeLayout {
    pub fn new(fuse: Fuse) -> Self {
        let text = |value: &str| value.to_string();
        let names = StoredNames {
            vendor: text("test"),
            system_directory: text(SYSTEM),
            internal_prefix: text("x-test-internal-"),
            internal_prefix_capitalised: text("X-Test-Internal-"),
            user_prefix: text("x-test-meta-"),
            multipart_checksum_key: text("checksum"),
            multipart_checksum_type_key: text("checksum-type"),
        };
        Self { fuse, names }
    }

    fn check(&self, error: LayoutError) -> Result<(), LayoutError> {
        if self.fuse.blows() {
            return Err(error);
        }
        Ok(())
    }
}

impl LayoutFormat for FakeLayout {
    fn names(&self) -> &StoredNames {
        &self.names
    }

    fn internal_name<'key>(&self, metadata_key: &'key str) -> Option<&'key str> {
        metadata_key.strip_prefix("x-test-internal-")
    }

    fn user_name<'key>(&self, _: &'key str) -> Option<&'key str> {
        None
    }

    fn decode_format(&self, record: &[u8]) -> Result<DriveFormat, LayoutError> {
        self.check(LayoutError::UnreadableRecord("fuse".to_string()))?;
        let text = record.strip_prefix(b"drive:");
        let text = text.ok_or_else(|| LayoutError::UnreadableRecord("fake".to_string()))?;
        let text = String::from_utf8_lossy(text);
        let (this, distribution) = text.split_once(';').unwrap_or((&text, "SIPMOD+PARITY"));
        let id = |text: &str| DriveId(text.to_string());
        Ok(DriveFormat {
            this: id(this),
            sets: vec![vec![id("a"), id("b")]],
            distribution: distribution.to_string(),
            ..DriveFormat::default()
        })
    }

    fn decode_identity(&self, record: &[u8]) -> Result<DriveFormat, LayoutError> {
        self.decode_format(record)
    }

    fn encode_format(&self, _: &DriveFormat) -> Vec<u8> {
        Vec::new()
    }

    fn position(&self, format: &DriveFormat) -> Result<DrivePosition, LayoutError> {
        self.check(LayoutError::OfflineDrive)?;
        let drive = format.sets[0].iter().position(|id| *id == format.this);
        let drive = drive.ok_or(LayoutError::UnlistedDrive)?;
        Ok(DrivePosition { set: 0, drive })
    }

    fn drive_id(&self, id: [u8; 16]) -> DriveId {
        DriveId(hex(id))
    }

    fn deployment_id(&self, id: [u8; 16]) -> DeploymentId {
        DeploymentId {
            text: hex(id),
            bytes: id,
        }
    }

    fn system_path(&self, place: SystemPlace) -> String {
        format!("{SYSTEM}/{}", system_name(place))
    }

    fn check_write_key(&self, _: &str) -> Result<(), LayoutError> {
        Ok(())
    }

    fn stored_name(&self, key: &str) -> Result<String, LayoutError> {
        self.check(LayoutError::InvalidPath)?;
        Ok(key.strip_suffix('/').map_or_else(|| key.to_string(), |folder| format!("{folder}__XLDIR__")))
    }

    fn object_key(&self, stored_name: &str) -> String {
        let folder = stored_name.strip_suffix("__XLDIR__");
        folder.map_or_else(|| stored_name.to_string(), |folder| format!("{folder}/"))
    }

    fn object_directory(&self, bucket: &str, key: &str) -> Result<String, LayoutError> {
        Ok(format!("{bucket}/{}", self.stored_name(key)?))
    }

    fn file_path(&self, directory: &str, file: ObjectFile) -> Result<String, LayoutError> {
        self.check(LayoutError::NameTooLong)?;
        if directory.is_empty() || directory.split('/').any(|segment| segment == "..") {
            return Err(LayoutError::InvalidPath);
        }
        Ok(format!("{directory}/{}", file_name(file)))
    }

    fn entry(&self, name: &str) -> StoredEntry {
        match name {
            "xl.meta" => StoredEntry::Record,
            "xl.json" => StoredEntry::OldestRecord,
            "legacy" => StoredEntry::ConvertedData,
            "xl.meta.bkp" => StoredEntry::DataFile,
            _ if name.starts_with("part.") => StoredEntry::DataFile,
            _ if name.starts_with(".writable-check-") => StoredEntry::ProbeFile,
            _ if name.starts_with("DD-") => StoredEntry::OtherUuidSpelling,
            _ => name
                .strip_prefix("dd-")
                .and_then(unhex)
                .map_or(StoredEntry::Other, |id| StoredEntry::DataDirectory(DataDirId(id))),
        }
    }

    fn part_number(&self, _: &str) -> Option<u32> {
        None
    }

    fn upload_name(&self, upload: [u8; 16], _: i64) -> String {
        hex(upload)
    }

    fn upload_started_ns(&self, _: &str) -> Option<i64> {
        None
    }

    fn older_upload_started_ns(&self, _: &str) -> Option<i64> {
        None
    }

    fn upload_set(&self, _: &str, _: &str) -> String {
        String::new()
    }

    fn upload_directory(&self, _: &str, _: &str, upload_name: &str) -> String {
        upload_name.to_string()
    }

    fn upload_id(&self, _: &str, upload_name: &str) -> String {
        upload_name.to_string()
    }

    fn upload_of(&self, upload_id: &str) -> Result<Option<String>, LayoutError> {
        Ok(Some(upload_id.to_string()))
    }
}
