use super::*;

/// The destination that is there and that is not read: an XL2 record of another major version, one that is cut inside its
/// header, and bytes of no format at all, as the content of a legacy xl.json that does not parse.
fn unreadable() -> Vec<(&'static str, Vec<u8>)> {
    let mut other_major = b"XL2 ".to_vec();
    other_major.extend_from_slice(&[0x09, 0x00, 0x03, 0x00]);
    other_major.extend_from_slice(&[0xc6, 0, 0, 0, 3, 3, 3, 0]);
    vec![
        ("rotten record", ROTTEN_XL_META.to_vec()),
        ("unsupported major version", other_major),
        ("cut header", b"XL2 \x01\x00".to_vec()),
        ("garbage", b"this is not a record, and no json either".to_vec()),
    ]
}

#[tokio::test]
async fn a_rename_into_a_record_that_cannot_be_read_is_refused_and_leaves_it_unless_it_heals_the_object() {
    let (drive, dir) = open_drive("rename-unreadable-destination", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    for (case, content) in unreadable() {
        std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
        std::fs::write(dir.child("photos/obj/xl.meta"), &content).unwrap();

        let staged = inline_upload("photos", ".tmp/unreadable", VERSION_A, b"hello");
        let error = drive
            .rename_data(&ctx, &rename_within("photos", ".tmp/unreadable", "obj"), staged, s3lite_types::cmd::RenameOptions::default())
            .await
            .unwrap_err();
        assert!(is(&error, StorageError::FileCorrupt), "{case}: the only metadata of the versions of the object is not written over: {error:#}");
        assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), content, "{case}: the record is left exactly as it was");

        let mut healing = inline_upload("photos", ".tmp/healed", VERSION_A, b"hello");
        healing.set_healing();
        drive
            .rename_data(&ctx, &rename_within("photos", ".tmp/healed", "obj"), healing, s3lite_types::cmd::RenameOptions::default())
            .await
            .unwrap();
        assert_ne!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), content, "{case}: a heal brings the object back from the other drives and writes it again");
    }
}

#[tokio::test]
async fn a_destination_of_no_bytes_holds_no_version_and_is_written_as_one_that_is_not_there() {
    // the server reads the destination only when it has bytes, so an empty file is as good as none: nothing is lost
    let (drive, dir) = open_drive("rename-empty-destination", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), b"").unwrap();
    let staged = inline_upload("photos", ".tmp/empty", VERSION_A, b"hello");
    drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/empty", "obj"), staged, s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap();
    assert!(!std::fs::read(dir.child("photos/obj/xl.meta")).unwrap().is_empty());
}
