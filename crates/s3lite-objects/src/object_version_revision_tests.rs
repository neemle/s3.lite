use crate::internal::http as xhttp;
use crate::*;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(crate) fn object_info() -> FileInfo {
    let mut info = new_file_info("report.csv", 2, 2);
    info.volume = "reports".into();
    info.version_id = "11111111-1111-4111-8111-111111111111".into();
    info.data_dir = "22222222-2222-4222-8222-222222222222".into();
    info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    info.erasure.index = 1;
    info.size = 4;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: 4,
        actual_size: 4,
        ..Default::default()
    }];
    info
}

fn encoded(info: FileInfo) -> XlMetaV2ShallowVersion {
    let mut metadata = XlMetaV2::default();
    metadata.add_version(info).unwrap();
    metadata.versions.into_iter().next().unwrap()
}

mod restore_revision_tests;
mod type_version_tests;
