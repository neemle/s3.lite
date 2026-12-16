//! Paths found on the drives of the stored sample volumes, all in alternate naming.

use super::spelled;
use super::support::{bytes, layout};
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DataDirId, ObjectFile, PartHome, SystemPlace};

const UPLOAD: &str = "e6b06728-3028-4093-8bec-0fcb11bd41e5x1794606069612249985";
const UPLOADS: &str = "multipart/b5b736db7fd736492b8507cd9bfff3bf0d0c1fe1aca9673171d311c6165c2486";

#[test]
fn the_files_of_stored_objects_are_where_the_layout_puts_them() {
    let format = layout(spelled("{v}"));
    let data = DataDirId(bytes("68f7265e-d68a-416d-884e-ee00f4578563"));
    let part = ObjectFile::Part(PartHome::DataDirectory(data), 2);
    let object = format.object_directory("data1", "big/multi.bin").unwrap();
    assert_eq!(
        format.file_path(&object, part).unwrap(),
        "data1/big/multi.bin/68f7265e-d68a-416d-884e-ee00f4578563/part.2"
    );
    let folder = format.object_directory("plain", "folder/").unwrap();
    assert_eq!(
        format.file_path(&folder, ObjectFile::Record).unwrap(),
        "plain/folder__XLDIR__/xl.meta"
    );
}

#[test]
fn the_records_under_the_system_directory_are_where_the_layout_puts_them() {
    let format = layout(spelled("{v}"));
    let system = &format.names().system_directory;
    let cache = format
        .object_directory(system, "buckets/empty/.usage-cache.bin")
        .unwrap();
    let data = DataDirId(bytes("70eb73a9-7821-452e-acba-c3f4881eb5a7"));
    assert_eq!(
        format.file_path(&cache, ObjectFile::RecordBackup(data)).unwrap(),
        spelled(".{v}.sys/buckets/empty/.usage-cache.bin/70eb73a9-7821-452e-acba-c3f4881eb5a7/xl.meta.bkp")
    );
    assert_eq!(
        format
            .file_path(&format.system_path(SystemPlace::PoolState), ObjectFile::Record)
            .unwrap(),
        spelled(".{v}.sys/pool.bin/xl.meta")
    );
    assert_eq!(
        format.system_path(SystemPlace::PendingRepairs),
        spelled(".{v}.sys/buckets/.heal/mrf/list.bin")
    );
}

#[test]
fn an_unfinished_upload_is_where_the_layout_puts_it() {
    let format = layout(spelled("{v}"));
    let below = format.upload_directory("plain", "mp-abandoned", UPLOAD);
    let upload = format!("{}/{below}", format.system_path(SystemPlace::Multipart));
    assert_eq!(upload, format!("{}/{UPLOADS}/{UPLOAD}", spelled(".{v}.sys")));
    let data = DataDirId(bytes("9d24ef41-a5ca-423e-b92e-d521fd839f43"));
    let files = [
        (ObjectFile::Record, "xl.meta"),
        (
            ObjectFile::Part(PartHome::DataDirectory(data), 1),
            "9d24ef41-a5ca-423e-b92e-d521fd839f43/part.1",
        ),
        (
            ObjectFile::PartRecord(data, 1),
            "9d24ef41-a5ca-423e-b92e-d521fd839f43/part.1.meta",
        ),
    ];
    for (file, name) in files {
        assert_eq!(format.file_path(&upload, file).unwrap(), format!("{upload}/{name}"));
    }
}
