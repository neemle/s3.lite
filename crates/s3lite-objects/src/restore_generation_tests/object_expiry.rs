use crate::internal::bucket::lifecycle;
use s3lite_ports::ports::storage::StoragePath;
use s3lite_time::Timestamp;

use super::*;

fn expiry_options(version_id: &str) -> ObjectOptions {
    let mut options = ObjectOptions {
        versioned: true,
        version_id: version_id.into(),
        ..Default::default()
    };
    options.expiration.expire = true;
    options
}

fn noncurrent_rule(prefix: &str) -> lifecycle::Lifecycle {
    let xml = format!(
        concat!(
            "<LifecycleConfiguration><Rule><ID>expire-old-reports</ID><Status>Enabled</Status>",
            "<Filter><Prefix>{}</Prefix></Filter><NoncurrentVersionExpiration>",
            "<NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>"
        ),
        prefix,
    );
    lifecycle::parse_lifecycle_config(xml.as_bytes()).unwrap()
}

fn restored_version() -> FileInfo {
    let mut info = object_info();
    info.transition_status = lifecycle::TRANSITION_COMPLETE.into();
    info.transition_tier = "archive".into();
    info.transitioned_obj_name = "archive-key".into();
    info.transition_version_id = "remote-revision-1".into();
    info.metadata.insert(
        xhttp::AMZ_RESTORE.into(),
        "ongoing-request=false, expiry-date=\"Tue, 02 Jan 2024 03:04:05 GMT\"".into(),
    );
    info
}

pub(super) async fn set_with_history(latest: &FileInfo, older: &FileInfo) -> ErasureObjects {
    let mut disks = Vec::new();
    for position in 0..4 {
        let disk = drive_with(latest.clone(), position);
        let mut shard = older.clone();
        shard.erasure.index = shard.erasure.distribution[position];
        disk.write_metadata(
            &Ctx::background(),
            String::new(),
            StoragePath::new("reports", "report.csv"),
            shard,
        )
        .await
        .unwrap();
        disks.push(Some(disk as Arc<dyn StorageAPI>));
    }
    erasure_set(disks)
}

mod expiry_removes_tests;
mod expiry_queued_tests;
