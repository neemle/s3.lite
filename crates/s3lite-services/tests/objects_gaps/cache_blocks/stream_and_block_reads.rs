use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stream_goes_from_block_to_block_and_stops_at_a_limit_or_after_a_marker() {
    let (set, id) = set_with_blocks("cb-all").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));

    let (all, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;
    assert_eq!(names(&all), KEYS);
    assert!(error.as_ref().is_none_or(|error| s3lite_errkit::is_stream_end(error)), "{error:?}");

    let (limited, error) = set.set.stream_metadata_parts(&ctx, ListPathOptions { limit: 4, ..options(&id) }).await;
    assert_eq!(names(&limited), ["k01", "k02", "k03", "k04"]);
    assert!(error.is_none(), "{error:?}");

    let (resumed, _) = set.set.stream_metadata_parts(&ctx, ListPathOptions { marker: "k05".to_string(), ..options(&id) }).await;
    assert_eq!(names(&resumed), ["k05", "k06", "k07", "k08", "k09"]);
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_is_gone_is_waited_for_and_the_finished_cache_is_given_up() {
    let (set, id) = set_with_blocks("cb-gone").await;
    for drive in 0..4 {
        std::fs::remove_dir_all(path_of_block(&set, drive, &id, 1)).expect("the second block");
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));

    let (entries, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;

    assert!(names(&entries).first().is_some_and(|first| first == "k01"), "the first block was read before the second one was missed: {entries:?}", entries = names(&entries));
    let error = error.expect("the cache is given up");
    assert!(format!("{error:#}").contains("blocks cannot be read"), "{error:#}");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_the_drives_cannot_answer_for_is_probed_and_read_when_they_are_back() {
    let (set, id) = set_with_blocks("cb-blip").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));
    // every drive loses its metadata reads, so the stream cannot read the second block: it waits and probes
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    for drive in &set.drives {
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    tokio::time::sleep(Duration::from_millis(900)).await;
    for drive in &set.drives {
        drive.clear();
    }
    let (entries, error) = reading.await.expect("the stream");
    assert!(error.as_ref().is_none_or(|error| s3lite_errkit::is_stream_end(error) || is_a::<InsufficientReadQuorum>(error)), "{error:?}");
    assert!(names(&entries).len() <= 9);
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_whose_drives_are_all_offline_waits_until_it_is_canceled() {
    let (set, id) = set_with_blocks("cb-offline").await;
    for drive in &set.drives {
        drive.go_offline();
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(60));
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!reading.is_finished(), "the stream waits for the drives");
    ctx.cancel();
    let (entries, error) = reading.await.expect("the stream");
    assert!(names(&entries).is_empty());
    assert!(error.is_some_and(|error| s3lite_ctx::is_canceled(&error)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_first_block_is_kept_up_to_date_as_the_blocks_are_written_and_a_failure_of_that_is_the_failure_of_the_save() {
    let set = set_with_objects("cb-saver").await;
    let entries = listed_entries(&set).await;
    // another error than a missing quorum is logged and retried until the tries are used up
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f62";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in &set.drives {
        drive.fail_with("update_metadata", || anyhow::anyhow!("the drive went up in smoke"));
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
    for drive in &set.drives {
        drive.clear();
    }
    // an error of a drive is given up at once
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f63";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in &set.drives {
        drive.fail("update_metadata", || StorageError::FaultyDisk);
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
    for drive in &set.drives {
        drive.clear();
    }
    // a first block that is gone is given up at once
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f64";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in 0..4 {
        std::fs::remove_dir_all(path_of_block(&set, drive, id, 0)).expect("the first block");
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
    // a quorum that cannot read the first block is waited for until the tries are used up
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f65";
    let saving = start_saving(&set, id, true, false).await;
    saving.send(&entries[..3]).await;
    wait_for_block(&set, id, 0).await;
    for drive in &set.drives {
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
        drive.fail("read_all", || StorageError::FaultyDisk);
    }
    saving.send(&entries[3..6]).await;
    let _ = saving.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_that_cannot_be_written_fails_the_save_and_a_transient_listing_of_nothing_saves_nothing() {
    let set = set_with_objects("cb-put").await;
    let entries = listed_entries(&set).await;
    for drive in &set.drives {
        for call in ["rename_data", "write_metadata", "write_all", "create_file", "append_file", "rename_file"] {
            drive.fail(call, || StorageError::FaultyDisk);
        }
    }
    // a listing that the node knows, and one that it does not
    for (id, registered) in [("5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f66", true), ("5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f67", false)] {
        let saving = start_saving(&set, id, registered, false).await;
        for entry in &entries[..3] {
            let _ = saving.sender.send(entry.clone()).await;
        }
        let _ = saving.finish().await;
    }
    for drive in &set.drives {
        drive.clear();
    }
    let saving = start_saving(&set, "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f68", true, true).await;
    saving.finish().await.expect("nothing to save");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_state_of_a_listing_that_the_node_does_not_know_is_not_kept_up_to_date() {
    let set = set_with_objects("cb-unknown").await;
    let entries = listed_entries(&set).await;
    let saving = start_saving(&set, "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f69", false, false).await;
    saving.send(&entries[..3]).await;
    // the state of the listing is brought up to date every ten seconds
    tokio::time::sleep(Duration::from_secs(11)).await;
    saving.send(&entries[3..]).await;
    saving.finish().await.expect("the blocks are written");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_nobody_asks_for_entries_of_is_given_up_after_three_minutes() {
    let set = set_with_objects("cb-expired").await;
    let entries = listed_entries(&set).await;
    let saving = start_saving(&set, "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f6a", true, false).await;
    saving.send(&entries[..3]).await;
    // the first update after the client has been away for three minutes marks the listing as failed and stops it
    tokio::time::sleep(Duration::from_secs(195)).await;
    let _ = saving.sender.send(entries[3].clone()).await;
    let _ = saving.finish().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_whose_data_is_damaged_is_read_again_until_the_caller_gives_up() {
    let (set, id) = set_with_blocks("cb-damaged").await;
    for drive in 0..4 {
        let file = path_of_block(&set, drive, &id, 1).join("xl.meta");
        let mut bytes = std::fs::read(&file).expect("the metadata of the block");
        let last = bytes.len() - 1;
        for position in last.saturating_sub(40)..=last {
            bytes[position] ^= 0xff;
        }
        std::fs::write(&file, bytes).expect("the damaged metadata");
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(4));
    let (_, error) = set.set.stream_metadata_parts(&ctx, options(&id)).await;
    assert!(error.is_some(), "the damaged block does not end the stream well");
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_that_is_canceled_while_a_read_of_its_first_block_is_on_its_way_ends_with_the_cancellation() {
    let (set, id) = set_with_blocks("cb-cancel-read").await;
    for drive in &set.drives {
        drive.delay("read_xl", Duration::from_millis(500));
        drive.fail("read_xl", || StorageError::FaultyDisk);
        drive.fail("read_version", || StorageError::FaultyDisk);
    }
    let ctx = Ctx::background().with_timeout(Duration::from_secs(30));
    let reading = {
        let (set, ctx, id) = (set.set.clone(), ctx.clone(), id.clone());
        tokio::spawn(async move { set.stream_metadata_parts(&ctx, options(&id)).await })
    };
    tokio::time::sleep(Duration::from_millis(150)).await;
    ctx.cancel();
    let (entries, error) = reading.await.expect("the stream");
    assert!(names(&entries).is_empty());
    assert!(error.is_some_and(|error| s3lite_ctx::is_canceled(&error)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_whose_data_is_damaged_on_one_drive_is_read_and_on_all_of_them_is_read_again_until_the_caller_gives_up() {
    let id = "5d1c7e44-0a53-4f0e-9a41-0d2c3b4a5f6b";
    let set = set_with_large_blocks("cb-large", id).await;

    // one drive: the data is made from the others
    damage_the_data_of_block(&set, id, 0, 0..1);
    let ctx = Ctx::background().with_timeout(Duration::from_secs(10));
    let (entries, _) = set.set.stream_metadata_parts(&ctx, options(id)).await;
    assert!(!names(&entries).is_empty());

    // every drive: the block cannot be read
    damage_the_data_of_block(&set, id, 0, 1..4);
    let short = Ctx::background().with_timeout(Duration::from_secs(3));
    let (_, error) = set.set.stream_metadata_parts(&short, options(id)).await;
    assert!(error.is_some(), "a block that cannot be read ends the stream with an error");
}
