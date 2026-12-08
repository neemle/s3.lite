//! The cleaning of an object whose inline data carries a damaged key. The checksum of an xl.meta does not cover the inline
//! data, so a bit can flip in a key and the metadata still loads.
use super::*;
use std::time::{Duration, UNIX_EPOCH};

#[tokio::test]
async fn cleaning_leaves_metadata_unwritten_when_a_damaged_inline_key_names_nothing_to_remove() {
    let (drive, dir) = open_drive("clean-damaged-key", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();

    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(inline_upload("photos", "obj", VERSION_A, b"hello")).unwrap();
    let mut meta = xl.append_to(vec![]).unwrap();
    let inline_offset = meta.len() - xl.data.len();
    let key_offset = xl.data.windows(VERSION_A.len()).position(|key| key == VERSION_A.as_bytes()).unwrap();
    // no longer UTF-8: the list of the keys names it by a form that matches no stored key
    meta[inline_offset + key_offset] ^= 0x80;

    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    let path = dir.child("photos/obj/xl.meta");
    std::fs::write(&path, &meta).unwrap();
    let written = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_times(std::fs::FileTimes::new().set_modified(written)).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), meta);
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), written, "nothing was removed, so nothing is written");
}
