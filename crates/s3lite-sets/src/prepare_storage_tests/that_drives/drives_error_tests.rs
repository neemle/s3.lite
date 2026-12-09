use super::*;

#[tokio::test]
async fn an_error_of_an_endpoint_is_printed_once_when_asked_once_and_again_after_two_more_occurrences_otherwise() {
    let dirs = Dirs::new("print", 2);
    let node = Node::over(&dirs);
    let (app, endpoint) = (node.deps.app, node.pools[0].endpoints[0].clone());
    let other = node.pools[0].endpoints[1].clone();
    let error = anyhow!("the drive does not answer");
    let call = |endpoint: &Endpoint, once: bool| print_endpoint_error(app.host_ports(), endpoint, &error, once);
    let count = || counts(app, &endpoint).get("the drive does not answer").copied();

    call(&endpoint, true);
    assert_eq!(count(), Some(1), "the first report counts the error");
    call(&endpoint, true);
    assert_eq!(count(), Some(1), "a report that is only made once is not repeated");

    // the reports that are not limited to one count up; the third occurrence is printed and the count goes back by two
    let mut seen = Vec::new();
    for _ in 0..6 {
        call(&endpoint, false);
        seen.push(count());
    }
    assert_eq!(seen, vec![Some(2), Some(3), Some(2), Some(3), Some(2), Some(3)]);

    // an endpoint that was not reported before starts to count at one, and another error of an endpoint is counted apart
    call(&other, false);
    assert_eq!(counts(app, &other).get("the drive does not answer"), Some(&1));
    print_endpoint_error(app.host_ports(), &endpoint, &anyhow!("another error"), false);
    assert_eq!(counts(app, &endpoint).get("another error"), Some(&1));
    assert_eq!(counts(app, &endpoint).get("the drive does not answer"), Some(&3));
}

#[test]
fn a_wait_for_the_formats_goes_on_for_every_error_that_a_later_try_can_cure_and_ends_for_any_other() {
    let started = Instant::now();
    let curable: Vec<Error> = vec![
        PeerError::NotFirstDisk.into(),
        PeerError::FirstDiskWait.into(),
        ErasureError::ReadQuorum.into(),
        ErasureError::WriteQuorum.into(),
        FormatInitError::ErasureV3ThisEmpty.into(),
        Error::from(ErasureError::ReadQuorum).context("wrapped (offline-drives=2/4)"),
    ];
    for error in curable {
        let text = format!("{error:#}");
        assert!(log_format_wait(error, 4, started).is_ok(), "{text}");
    }

    let refused = log_format_wait(anyhow!("the drives belong to another deployment"), 4, started).expect_err("an error that waiting does not cure");
    assert_eq!(refused.to_string(), "the drives belong to another deployment");
    assert!(log_format_wait(StorageError::DiskNotFound.into(), 4, started).is_err());
}

#[test]
fn the_quorum_error_names_the_drives_that_did_not_answer_and_stays_the_quorum_error() {
    let formats = vec![Some(FormatErasureV3::default()), None, None, Some(FormatErasureV3::default())];

    let error = offline_drives_error(ErasureError::ReadQuorum.into(), &formats);

    assert!(error.to_string().contains("(offline-drives=2/4)"), "{error:#}");
    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "a node that starts before its peers keeps waiting only if the quorum error is in the chain");
}

// ----------------------------------------------------------------------------- the drives that cannot be used

#[tokio::test]
async fn the_drives_of_a_deployment_with_several_endpoints_that_cannot_be_used_are_reported_and_retried() {
    catch_exits();
    let dirs = Dirs::new("log-retry", 4);
    let node = Node::over(&dirs);
    let pool = node.pool(false);
    let errors: Vec<Option<Error>> = vec![None, Some(StorageError::DiskNotFound.into()), Some(StorageError::XLBackend.into()), Some(anyhow!("a broken drive"))];

    pool.log_drive_errors(&node.deps, false, &errors).await;
    // a drive that does not answer is looked for on the network when the report is verbose
    pool.log_drive_errors(&node.deps, true, &errors).await;
    pool.log_drive_error(&node.deps, true, 2, &StorageError::UnformattedDisk.into()).await;

    assert!(exits().is_empty(), "with other endpoints to wait for no drive is fatal: {:?}", exits());
}

#[tokio::test]
async fn a_deployment_of_one_endpoint_ends_when_its_drive_cannot_be_used() {
    catch_exits();
    let dirs = Dirs::new("log-fatal", 1);
    let node = Node::over(&dirs);
    let pool = node.pool(true);

    pool.log_drive_error(&node.deps, false, 0, &anyhow!("a broken drive")).await;
    assert_eq!(exits(), vec![1], "an unusable drive of a single endpoint is fatal");

    pool.log_drive_error(&node.deps, true, 0, &StorageError::DiskNotFound.into()).await;
    assert_eq!(exits(), vec![1, 1], "so is a drive that cannot be reached");

    pool.log_drive_error(&node.deps, true, 0, &StorageError::UnformattedDisk.into()).await;
    assert_eq!(exits(), vec![1, 1], "a drive that is only unformatted is not an error");
}

#[tokio::test]
async fn the_formats_of_drives_that_are_all_unreachable_are_reported_as_a_lack_of_quorum_with_their_count() {
    catch_exits();
    let dirs = Dirs::new("load-unreachable", 1);
    let node = Node::over(&dirs);
    let pool = node.pool(true);

    let error = connect_load_init_formats(&node.deps, true, &[None], &pool).await.expect_err("no format in quorum");

    assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum), "{error:#}");
    assert!(error.to_string().contains("(offline-drives=1/1)"), "{error:#}");
    assert_eq!(exits(), vec![1], "the only drive of the deployment cannot be reached");
}

// ----------------------------------------------------------------------------- the wait for the formats

#[tokio::test]
async fn a_pool_without_endpoints_or_with_an_empty_shape_is_an_invalid_argument() {
    let dirs = Dirs::new("shape", 4);
    let node = Node::over(&dirs);
    let endpoints = node.pools[0].endpoints.clone();
    let empty = Endpoints::default();
    let shapes = [
        FormatPool { first_disk: true, endpoints: &empty, pool_count: 1, set_count: 1, set_drive_count: 4, deployment_id: "" },
        FormatPool { first_disk: true, endpoints: &endpoints, pool_count: 1, set_count: 0, set_drive_count: 4, deployment_id: "" },
        FormatPool { first_disk: true, endpoints: &endpoints, pool_count: 1, set_count: 1, set_drive_count: 0, deployment_id: "" },
    ];

    for pool in shapes {
        let error = wait_for_format_erasure(&node.deps, &pool).await.err().expect("refused");
        assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "{error:#}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_server_formats_the_drives_and_a_later_start_reads_the_same_format_back() {
    let dirs = Dirs::new("format-first", 4);
    let node = Node::over(&dirs);

    let (disks, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");

    assert!(disks.iter().all(Option::is_some) && disks.len() == 4);
    assert_eq!((format.erasure.sets.len(), format.erasure.sets[0].len()), (1, 4));
    assert!(!format.format_meta_v1.id.is_empty());
    assert_eq!(node.deps.host.node.deployment_id(), format.format_meta_v1.id, "the deployment ID is taken from the format");
    for drive in 0..4 {
        assert!(dirs.format_file(drive, &node.deps).exists(), "the format of drive {drive}");
    }

    let (_, again) = wait_for_format_erasure(&node.deps, &node.pool(false)).await.expect("the formats are read back");
    assert_eq!(again.format_meta_v1.id, format.format_meta_v1.id);
    assert_eq!(again.erasure.sets, format.erasure.sets);
}

#[tokio::test(flavor = "multi_thread")]
async fn drives_whose_formats_name_no_deployment_end_the_start() {
    let dirs = Dirs::new("format-no-id", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    for drive in 0..4 {
        let file = dirs.format_file(drive, &node.deps);
        let text = std::fs::read_to_string(&file).expect("the format");
        assert!(text.contains(&format.format_meta_v1.id));
        std::fs::write(&file, text.replace(&format.format_meta_v1.id, "")).expect("the format has no deployment ID");
    }

    let error = wait_for_format_erasure(&node.deps, &node.pool(false)).await.err().expect("the start is refused");

    assert!(error.to_string().contains("deployment ID missing"), "{error:#}");
}

#[tokio::test]
async fn drives_that_are_all_the_same_unusable_thing_end_the_start_with_that_error() {
    let dirs = Dirs::new("format-files", 4);
    for drive in 0..4 {
        dirs.make_a_file(drive);
    }
    let node = Node::over(&dirs);

    let error = wait_for_format_erasure(&node.deps, &node.pool(true)).await.err().expect("the start is refused");

    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotDir), "{error:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_not_first_waits_for_the_first_one_to_format_the_drives_until_it_is_stopped() {
    let dirs = Dirs::new("format-not-first", 4);
    let node = Node::over(&dirs);
    let pool = node.pool(false);

    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), node.stop_after(1500));

    let error = result.err().expect("the wait ends with the stop");
    assert!(error.to_string().contains("gracefully stopped"), "{error:#}");
    assert!(!dirs.format_file(0, &node.deps).exists(), "a server that is not the first formats nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_server_waits_for_the_other_drives_to_come_back_with_their_formats() {
    let dirs = Dirs::new("format-first-waits", 4);
    let node = Node::over(&dirs);
    let (_, format) = wait_for_format_erasure(&node.deps, &node.pool(true)).await.expect("the drives are formatted");
    let files: Vec<PathBuf> = (1..4).map(|drive| dirs.format_file(drive, &node.deps)).collect();
    let saved = read_all(&files);
    for file in &files {
        std::fs::remove_file(file).expect("a format is lost");
    }
    let pool = node.pool(true);
    let restore = async {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        for (file, content) in files.iter().zip(&saved) {
            std::fs::write(file, content).expect("the format is back");
        }
    };

    let started = Instant::now();
    let (result, ()) = tokio::join!(wait_for_format_erasure(&node.deps, &pool), restore);

    let (_, waited) = result.expect("the start goes on when the formats are back");
    assert_eq!(waited.format_meta_v1.id, format.format_meta_v1.id);
    assert!(started.elapsed() >= Duration::from_millis(1400), "it waited for the drives");
}

#[test]
fn a_drive_position_requires_a_matching_format_and_an_online_identifier() {
    use crate::{find_disk_index, find_disk_index_by_disk_id};
    use s3lite_erasure::cmd::OFFLINE_DISK_UUID;

    let mut reference = FormatErasureV3::default();
    reference.erasure.sets = [["first", "second"], ["third", OFFLINE_DISK_UUID]]
        .map(|set| set.map(str::to_string).to_vec())
        .to_vec();
    let mut candidate = reference.clone();
    candidate.erasure.this = "third".to_string();
    assert_eq!(find_disk_index(&reference, &candidate).unwrap(), (1, 0));
    assert_eq!(find_disk_index_by_disk_id(&reference, "second").unwrap(), (0, 1));
    let error = find_disk_index_by_disk_id(&reference, "").unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskNotFound));
    assert!(
        find_disk_index_by_disk_id(&reference, "unknown")
            .unwrap_err()
            .to_string()
            .contains("DriveID: unknown not found")
    );
    assert!(
        find_disk_index_by_disk_id(&reference, OFFLINE_DISK_UUID)
            .unwrap_err()
            .to_string()
            .contains("is offline")
    );

    candidate.erasure.this = OFFLINE_DISK_UUID.to_string();
    assert!(
        find_disk_index(&reference, &candidate)
            .unwrap_err()
            .to_string()
            .contains("is offline")
    );
    candidate.erasure.this = "third".to_string();
    candidate.erasure.sets[0].swap(0, 1);
    assert!(
        find_disk_index(&reference, &candidate)
            .unwrap_err()
            .to_string()
            .contains("positions 0:0 do not match")
    );
}
