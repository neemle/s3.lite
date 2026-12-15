//! Operations of the drive, and what can be seen of the drive afterwards.
use crate::fixture::{BUCKET, Drive, FIRST, SECOND, ctx, stage, version};
use s3lite_ports::ports::storage::{DeleteVersionOpts, FileSlice, FileSource, RenameMove, StoragePath, VersionLoc};
use s3lite_types::cmd::{DeleteOptions, FileInfoVersions};
use s3lite_types::reloc::xl_consts::ReadOptions;

fn object() -> StoragePath {
    StoragePath::new(BUCKET, "obj")
}

fn location(version_id: &str) -> VersionLoc {
    VersionLoc { origvolume: BUCKET.to_string(), path: object(), version_id: version_id.to_string() }
}

fn with_data() -> ReadOptions {
    ReadOptions { read_data: true, ..Default::default() }
}

/// Operations that change the object, the volumes or a file.
#[derive(Clone, Copy, Debug)]
pub enum Change {
    WriteMetadata,
    RenameData,
    UpdateMetadata,
    DeleteVersion,
    DeleteVersions,
    MakeVolume,
    DeleteVolume,
    RenameFile,
    DeleteFile,
    DeleteBulk,
    CleanAbandoned,
    WriteAll,
    CreateFile,
    AppendFile,
    RenamePart,
}

pub const CHANGES: [Change; 15] = [
    Change::WriteMetadata,
    Change::RenameData,
    Change::UpdateMetadata,
    Change::DeleteVersion,
    Change::DeleteVersions,
    Change::MakeVolume,
    Change::DeleteVolume,
    Change::RenameFile,
    Change::DeleteFile,
    Change::DeleteBulk,
    Change::CleanAbandoned,
    Change::WriteAll,
    Change::CreateFile,
    Change::AppendFile,
    Change::RenamePart,
];

impl Change {
    /// Writers of a plain file may leave it partly written when they fail; only the object has to stay whole then.
    pub fn whole_or_nothing(self) -> bool {
        !matches!(self, Change::WriteAll | Change::CreateFile | Change::AppendFile | Change::RenamePart)
    }

    pub async fn run(self, drive: &Drive) -> anyhow::Result<()> {
        match self {
            Change::WriteMetadata | Change::RenameData | Change::UpdateMetadata => write_object(self, drive).await,
            Change::DeleteVersion | Change::DeleteVersions | Change::CleanAbandoned => remove_versions(self, drive).await,
            Change::MakeVolume | Change::DeleteVolume => volume(self, drive).await,
            Change::RenameFile | Change::DeleteFile | Change::DeleteBulk => remove_file(self, drive).await,
            _ => write_file(self, drive).await,
        }
    }
}

async fn write_object(change: Change, drive: &Drive) -> anyhow::Result<()> {
    let second = version("obj", SECOND, 200);
    match change {
        Change::WriteMetadata => drive.api().write_metadata(&ctx(), BUCKET.to_string(), object(), second).await,
        Change::RenameData => {
            let mv = stage(drive, &second).await?;
            drive.api().rename_data(&ctx(), mv, second, Default::default()).await.map(|_| ())
        }
        _ => {
            let mut first = version("obj", FIRST, 100);
            first.metadata.insert("etag".to_string(), "updated".to_string());
            drive.api().update_metadata(&ctx(), object(), first, Default::default()).await
        }
    }
}

async fn remove_versions(change: Change, drive: &Drive) -> anyhow::Result<()> {
    let first = version("obj", FIRST, 100);
    let options = DeleteOptions::default();
    match change {
        Change::DeleteVersion => {
            let options = DeleteVersionOpts { force_del_marker: false, opts: options };
            drive.api().delete_version(&ctx(), object(), first, options).await
        }
        Change::DeleteVersions => {
            let versions = FileInfoVersions { volume: BUCKET.to_string(), name: "obj".to_string(), versions: vec![first], ..Default::default() };
            let errors = drive.api().delete_versions(&ctx(), BUCKET.to_string(), vec![versions], options).await;
            errors.into_iter().flatten().next().map_or(Ok(()), Err)
        }
        _ => drive.api().clean_abandoned_data(&ctx(), BUCKET.to_string(), "obj".to_string()).await,
    }
}

async fn volume(change: Change, drive: &Drive) -> anyhow::Result<()> {
    match change {
        Change::MakeVolume => drive.api().make_vol_bulk(&ctx(), vec!["second".to_string()]).await,
        _ => drive.api().delete_vol(&ctx(), BUCKET.to_string(), true).await,
    }
}

async fn remove_file(change: Change, drive: &Drive) -> anyhow::Result<()> {
    let notes = || StoragePath::new(BUCKET, "notes");
    match change {
        Change::RenameFile => {
            let mv = RenameMove { src: notes(), dst: StoragePath::new(BUCKET, "moved/notes") };
            drive.api().rename_file(&ctx(), mv).await
        }
        Change::DeleteFile => drive.api().delete(&ctx(), BUCKET.to_string(), "notes".to_string(), DeleteOptions::default()).await,
        _ => drive.api().delete_bulk(&ctx(), BUCKET.to_string(), vec!["notes".to_string()]).await,
    }
}

async fn write_file(change: Change, drive: &Drive) -> anyhow::Result<()> {
    let large = vec![3u8; 9000];
    match change {
        Change::WriteAll => drive.api().write_all(&ctx(), BUCKET.to_string(), "notes".to_string(), large).await,
        Change::AppendFile => drive.api().append_file(&ctx(), BUCKET.to_string(), "notes".to_string(), large).await,
        Change::CreateFile => {
            let mut reader = &large[..];
            let source = FileSource { size: 9000, reader: &mut reader };
            drive.api().create_file(&ctx(), BUCKET.to_string(), StoragePath::new(BUCKET, "new/file"), source).await
        }
        _ => {
            let mv = RenameMove { src: StoragePath::new(BUCKET, "notes"), dst: StoragePath::new(BUCKET, "upload/part.1") };
            drive.api().rename_part(&ctx(), mv, b"part metadata".to_vec(), BUCKET.to_string()).await
        }
    }
}

/// What a client of the drive can see: the latest version of the object, the volumes and the files.
pub async fn observe(drive: &Drive) -> String {
    let object = match drive.api().read_version(&ctx(), location(""), with_data()).await {
        Ok(info) => {
            let etag = info.metadata.get("etag").cloned();
            let version_id = info.version_id.clone();
            let checked = drive.api().check_parts(&ctx(), BUCKET.to_string(), "obj".to_string(), info).await;
            let parts = checked.map(|response| response.results).unwrap_or_default();
            format!("{version_id} {etag:?} {parts:?}")
        }
        Err(_) => "no object".to_string(),
    };
    let volumes = drive.api().list_vols(&ctx()).await.unwrap_or_default();
    let mut volumes: Vec<String> = volumes.into_iter().map(|volume| volume.name).collect();
    volumes.sort();
    let mut files = Vec::new();
    for name in ["notes", "moved/notes", "new/file", "upload/part.1"] {
        let content = drive.api().read_all(&ctx(), BUCKET.to_string(), name.to_string()).await;
        files.push(content.ok().map(|bytes| (bytes.len(), bytes.first().copied())));
    }
    format!("{object} | {volumes:?} | {files:?}")
}

/// Operations that only read.
#[derive(Clone, Copy, Debug)]
pub enum Query {
    ReadVersion,
    ReadXl,
    ReadParts,
    ReadFile,
    ReadFileStream,
    ReadAll,
    ListDir,
    ListVolumes,
    StatVolume,
    StatFiles,
    CheckParts,
    VerifyFile,
    DiskInfo,
}

pub const QUERIES: [Query; 13] = [
    Query::ReadVersion,
    Query::ReadXl,
    Query::ReadParts,
    Query::ReadFile,
    Query::ReadFileStream,
    Query::ReadAll,
    Query::ListDir,
    Query::ListVolumes,
    Query::StatVolume,
    Query::StatFiles,
    Query::CheckParts,
    Query::VerifyFile,
    Query::DiskInfo,
];

impl Query {
    pub async fn run(self, drive: &Drive) -> anyhow::Result<String> {
        match self {
            Query::ReadFile | Query::ReadFileStream | Query::ReadAll => read_bytes(self, drive).await,
            Query::ListDir | Query::ListVolumes | Query::StatVolume | Query::StatFiles => list(self, drive).await,
            _ => read_metadata(self, drive).await,
        }
    }
}

async fn read_metadata(query: Query, drive: &Drive) -> anyhow::Result<String> {
    let api = drive.api();
    let info = version("obj", FIRST, 100);
    let owned = || (BUCKET.to_string(), "obj".to_string());
    Ok(match query {
        Query::ReadVersion => {
            let found = api.read_version(&ctx(), location(FIRST), with_data()).await?;
            format!("{} {}", found.version_id, found.size)
        }
        Query::ReadXl => format!("{:?}", api.read_xl(&ctx(), owned().0, owned().1, true).await?.buf.map(|bytes| bytes.len())),
        Query::ReadParts => {
            let paths = vec![format!("obj/{}/part.1.meta", info.data_dir)];
            format!("{}", api.read_parts(&ctx(), BUCKET.to_string(), paths).await?.len())
        }
        Query::CheckParts => format!("{:?}", api.check_parts(&ctx(), owned().0, owned().1, info).await?.results),
        Query::VerifyFile => format!("{:?}", api.verify_file(&ctx(), owned().0, owned().1, info).await?.results),
        _ => {
            let drive_info = api.disk_info(&ctx(), Default::default()).await?;
            format!("{} {}", drive_info.root_disk, drive_info.mount_path)
        }
    })
}

async fn read_bytes(query: Query, drive: &Drive) -> anyhow::Result<String> {
    let notes = || StoragePath::new(BUCKET, "notes");
    let mut bytes = vec![0u8; 3];
    match query {
        Query::ReadFile => {
            let slice = FileSlice { offset: 1, buf: &mut bytes };
            drive.api().read_file(&ctx(), notes(), slice, None).await?;
        }
        Query::ReadFileStream => {
            let mut stream = drive.api().read_file_stream(&ctx(), notes(), 1, 3).await?;
            tokio::io::AsyncReadExt::read_exact(&mut stream, &mut bytes).await?;
        }
        _ => bytes = drive.api().read_all(&ctx(), BUCKET.to_string(), "notes".to_string()).await?,
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn list(query: Query, drive: &Drive) -> anyhow::Result<String> {
    let api = drive.api();
    Ok(match query {
        Query::ListDir => {
            let mut names = api.list_dir(&ctx(), BUCKET.to_string(), StoragePath::new(BUCKET, ""), -1).await?;
            names.sort();
            format!("{names:?}")
        }
        Query::ListVolumes => format!("{}", api.list_vols(&ctx()).await?.len()),
        Query::StatVolume => api.stat_vol(&ctx(), BUCKET.to_string()).await?.name,
        _ => format!("{}", api.stat_info_file(&ctx(), BUCKET.to_string(), "obj/*".to_string(), true).await?.len()),
    })
}
