use crate::it_tests::common::{BUCKET, bucket_drive, ctx, object_version, staged_move};
use s3lite_types::cmd::{FileInfo, XlMetaV2};
use std::fs;

fn inline_version(version_id: &str, seconds: i64, data: &[u8]) -> FileInfo {
    let mut info = object_version("object", version_id, seconds);
    info.data_dir.clear();
    info.size = data.len() as i64;
    info.parts[0].size = info.size;
    info.parts[0].actual_size = info.size;
    info.data = Some(data.to_vec());
    info.set_inline_data();
    info
}

#[tokio::test]
async fn rename_writes_the_checked_encoding_for_generated_and_repaired_inline_data() {
    let drive = bucket_drive("rename-inline-encoding").await;
    let settings = drive.xl.host.xl_meta_settings();
    let incoming = inline_version("22222222-2222-4222-8222-222222222222", 1_700_000_001, b"new inline data");
    let previous = inline_version("11111111-1111-4111-8111-111111111111", 1_700_000_000, b"old inline data");

    let mut generated = XlMetaV2::with_settings(settings);
    generated.add_version(incoming.clone()).unwrap();
    let expected = generated.append_to(Vec::new()).unwrap();
    drive.xl
        .rename_data(&ctx(), &staged_move("fresh-stage", "fresh"), incoming.clone(), Default::default())
        .await
        .unwrap();
    assert_eq!(fs::read(drive.path(&format!("{BUCKET}/fresh/xl.meta"))).unwrap(), expected);

    let mut pristine = XlMetaV2::with_settings(settings);
    pristine.add_version(previous).unwrap();
    let mut interrupted = pristine.clone();
    interrupted.data.replace("33333333-3333-4333-8333-333333333333", b"incomplete inline data");
    let mut damaged_bytes = interrupted.append_to(Vec::new()).unwrap();
    damaged_bytes.pop().unwrap();
    let destination = drive.path(&format!("{BUCKET}/repaired"));
    fs::create_dir(&destination).unwrap();
    let metadata_path = destination.join("xl.meta");
    fs::write(&metadata_path, damaged_bytes).unwrap();

    pristine.add_version(incoming.clone()).unwrap();
    let expected = pristine.append_to(Vec::new()).unwrap();
    drive.xl.rename_data(&ctx(), &staged_move("repair-stage", "repaired"), incoming, Default::default()).await.unwrap();
    assert_eq!(fs::read(metadata_path).unwrap(), expected);
}
