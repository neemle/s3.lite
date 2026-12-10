use super::*;

#[tokio::test]
async fn the_last_queued_folder_that_cannot_be_handed_on_ends_the_walk() {
    let (_directory, drive) = LocalDirectory::drive();
    let ctx = Ctx::background();
    let options = WalkDirOptions { bucket: BUCKET.into(), recursive: true, ..Default::default() };
    let (send, receive) = tokio::sync::mpsc::channel(1);
    drop(receive);
    let volume = drive.get_vol_dir(BUCKET).unwrap();
    let mut walker = super::super::WalkDirState::new(&drive, &ctx, &options, send, volume);
    let mut stack = vec!["year/".to_string()];

    let error = walker.flush_directories(&mut stack).await.unwrap_err();

    assert_eq!(error.to_string(), "metacache stream closed", "the folder left on the stack never reached the reader");
    assert_eq!(stack, ["year/"], "the folder stays queued: the walk did not finish it");
}
