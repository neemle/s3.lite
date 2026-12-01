use super::object_upload::hello_body;
use super::*;
use crate::erasure_object::local_drive_tests::DriveDirectory;
use crate::internal::hash;
use crate::prelude::SysDirs;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_types::reloc::readers::new_put_obj_reader;
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn overwriting_an_unversioned_streamed_object_removes_its_old_shards() {
    let object = ObjectRef::new("reports", "report.csv");
    let mut directories = Vec::new();
    let mut disks = Vec::new();
    for _ in 0..4 {
        let (directory, disk) = DriveDirectory::create(object.bucket);
        std::fs::create_dir_all(directory.0.join(SysDirs::standard().tmp())).unwrap();
        directories.push(directory);
        disks.push(Some(disk));
    }
    let set = erasure_set(disks);
    lifecycle_policy::install(&set, None);
    let size = 768 * 1024;
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(vec![b'a'; size as usize])))),
        hash::Options {
            size,
            actual_size: size,
            ..Default::default()
        },
    )
    .unwrap();
    let options = ObjectOptions::default();
    set.put_object(
        object.bucket,
        object.object,
        &mut new_put_obj_reader(Arc::new(reader)),
        options.clone(),
    )
    .await
    .unwrap();
    let (old, _, _) = set
        .get_object_file_info(object.bucket, object.object, &options, false)
        .await
        .unwrap();
    assert!(!old.inline_data());
    let old_data: Vec<_> = directories
        .iter()
        .map(|directory| directory.0.join(object.bucket).join(object.object).join(&old.data_dir))
        .collect();
    assert!(old_data.iter().all(|directory| directory.join("part.1").is_file()));

    set.put_object(object.bucket, object.object, &mut hello_body(), options.clone())
        .await
        .unwrap();
    assert!(old_data.iter().all(|directory| !directory.exists()));
    let mut replacement = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), options)
        .await
        .unwrap();
    let mut data = Vec::new();
    replacement.reader.read_to_end(&mut data).await.unwrap();
    assert_eq!(data, b"hello");
}
