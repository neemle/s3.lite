use super::*;

#[tokio::test]
async fn a_rename_into_a_record_that_cannot_be_read_is_refused_and_leaves_it_unless_it_heals_the_object() {
    let (drive, dir) = open_drive("rename-unreadable-destination", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    std::fs::create_dir_all(dir.child("photos/obj")).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), ROTTEN_XL_META).unwrap();

    let staged = inline_upload("photos", ".tmp/unreadable", VERSION_A, b"hello");
    let error = drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/unreadable", "obj"), staged, s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "the only metadata of the versions of the object is not written over: {error:#}");
    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), ROTTEN_XL_META, "the record is left exactly as it was");

    let mut healing = inline_upload("photos", ".tmp/healed", VERSION_A, b"hello");
    healing.set_healing();
    drive
        .rename_data(&ctx, &rename_within("photos", ".tmp/healed", "obj"), healing, s3lite_types::cmd::RenameOptions::default())
        .await
        .unwrap();
    assert_ne!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), ROTTEN_XL_META, "a heal brings the object back from the other drives and writes it again");
}
