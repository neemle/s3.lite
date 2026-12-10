//! How stored versions reach read quorum and which drives, data and byte windows can serve the read.
use super::info_version::{file_info_from_raw, pick_latest_quorum_files_info, should_check_for_dangling};
use super::object_quorum::ObjectQuorum;
use super::quorum_outcome::QuorumOutcome;
use super::read_window::ReadWindow;
use crate::prelude::SysDirs;
use crate::*;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;

fn valid(object: &str, mod_time: Timestamp) -> FileInfo {
    let mut info = new_file_info(object, 2, 2);
    info.volume = "bkt".to_string();
    info.name = object.to_string();
    info.erasure.index = 1;
    info.mod_time = mod_time;
    info
}

fn kept(quorum: &mut ObjectQuorum) -> Vec<bool> {
    quorum.discard_inconsistent();
    quorum.online_meta.iter().map(|meta| meta.is_valid()).collect()
}

const VERSION: &str = "11111111-1111-4111-8111-111111111111";
const NEW_VERSION: &str = "22222222-2222-4222-8222-222222222222";

fn stored_version(version: &str, seconds: i64, data: &[u8]) -> FileInfo {
    let mut info = valid("obj", Timestamp::from_secs_nanos(seconds, 0));
    info.version_id = version.into();
    info.data_dir = "33333333-3333-4333-8333-333333333333".into();
    info.size = data.len() as i64;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: info.size,
        actual_size: info.size,
        ..Default::default()
    }];
    info.data = Some(data.to_vec());
    info
}

fn raw_meta(versions: impl IntoIterator<Item = FileInfo>) -> RawFileInfo {
    let mut metadata = XlMetaV2::default();
    for version in versions {
        metadata.add_version(version).unwrap();
    }
    RawFileInfo {
        buf: Some(metadata.append_to(Vec::new()).unwrap()),
    }
}

mod quorum_inline_tests;
mod version_object_tests;
