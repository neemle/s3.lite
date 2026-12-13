use super::*;

#[tokio::test(start_paused = true)]
async fn a_drive_that_goes_offline_refuses_calls_until_its_probe_succeeds_again() {
    let fixture = fixture("offline", 30_000, false);
    let disk = fixture.disk.clone();
    disk.go_offline("probe", anyhow!("it hung"));
    disk.go_offline("probe", anyhow!("a second report changes nothing"));
    assert!(disk.health.is_faulty());
    assert_eq!(disk.health.waiting.load(Ordering::SeqCst), 1, "the offline drive counts as waiting once");
    let error = disk.begin(&Ctx::background(), StorageMetric::ListVols, &[]).err().expect("refused");
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk), "{error:#}");

    tokio::time::sleep(Duration::from_secs(6)).await;
    assert!(!disk.health.is_faulty(), "the probe wrote, read and deleted its file: the drive is back");
    assert_eq!(disk.health.waiting.load(Ordering::SeqCst), 0);
    assert!(!tmp_dir(&fixture).join("probe").exists(), "the probe file is deleted again");
}

#[tokio::test(start_paused = true)]
async fn an_offline_drive_stays_offline_while_its_probe_fails() {
    let fixture = fixture("probefail", 30_000, false);
    let disk = fixture.disk.clone();
    // The temporary volume is a file: nothing can be written below it.
    std::fs::remove_dir_all(tmp_dir(&fixture)).unwrap();
    std::fs::write(tmp_dir(&fixture), b"in the way").unwrap();
    assert!(!disk.probe_write_read_delete("probe").await);
    disk.go_offline("probe", anyhow!("it hung"));
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(disk.health.is_faulty(), "two probes failed");

    std::fs::remove_file(tmp_dir(&fixture)).unwrap();
    std::fs::create_dir_all(tmp_dir(&fixture)).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!disk.health.is_faulty(), "the next probe succeeded");
}

#[tokio::test(start_paused = true)]
async fn an_incomplete_probe_read_cannot_confirm_the_drive_is_back() {
    let fixture = fixture("shortprobe", 30_000, false);
    let probe_path = tmp_dir(&fixture).join("probe");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let truncate_at_read = {
        let probe_path = probe_path.clone();
        Arc::new(move |event: &admin_types::TraceInfo| {
            if event.func_name == "os.OpenFileR" && probe_path.to_str() == Some(event.path.as_str()) {
                // The read has opened the file and will measure its size next.
                std::fs::OpenOptions::new().write(true).open(&probe_path).unwrap().set_len(1).unwrap();
            }
            false
        })
    };
    let bus = fixture.disk.storage.host.trace();
    bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(truncate_at_read)).unwrap();

    assert!(!fixture.disk.probe_write_read_delete("probe").await);
    assert_eq!(std::fs::metadata(probe_path).unwrap().len(), 1);
}

#[tokio::test]
async fn a_probe_unlinked_during_its_write_does_not_take_a_healthy_drive_offline() {
    let fixture = fixture("probe-unlinked", 30_000, false);
    let probe_path = tmp_dir(&fixture).join("probe");
    let (sender, _receiver) = tokio::sync::mpsc::channel(1);
    let done = tokio_util::sync::CancellationToken::new().drop_guard();
    let remove_open_probe = {
        let probe_path = probe_path.clone();
        Arc::new(move |event: &admin_types::TraceInfo| {
            if event.func_name == "os.OpenFileW" && probe_path.to_str() == Some(event.path.as_str()) {
                std::fs::remove_file(&probe_path).unwrap();
            }
            false
        })
    };
    let bus = fixture.disk.storage.host.trace();
    bus.subscribe(admin_types::TRACE_OS, sender, done.token().clone(), Some(remove_open_probe)).unwrap();

    fixture.disk.probe_write_read("probe").await;
    assert!(!probe_path.exists());
    assert!(!fixture.disk.health.is_faulty());
}

#[tokio::test(start_paused = true)]
async fn closing_the_drive_ends_the_probes_of_an_offline_drive() {
    let fixture = fixture("closeoffline", 30_000, false);
    let disk = fixture.disk.clone();
    disk.go_offline("probe", anyhow!("it hung"));
    disk.disk_ctx.cancel();
    tokio::time::sleep(Duration::from_secs(20)).await;
    assert!(disk.health.is_faulty(), "nobody probes a closed drive");
}

#[tokio::test(start_paused = true)]
async fn a_check_is_skipped_for_a_faulty_drive_and_after_a_recent_success() {
    let fixture = fixture("skip", 30_000, false);
    let disk = fixture.disk.clone();
    let started = tokio::time::Instant::now();
    disk.monitor_tick("probe", Duration::from_secs(3600)).await;
    assert_eq!(started.elapsed(), Duration::ZERO, "a success within the window: no check, no jitter wait");
    disk.health.faulty.store(true, Ordering::SeqCst);
    disk.monitor_tick("probe", Duration::ZERO).await;
    assert_eq!(started.elapsed(), Duration::ZERO, "a faulty drive is the business of its own monitor");
}

#[tokio::test(start_paused = true)]
async fn a_check_of_a_healthy_drive_writes_and_reads_the_probe_file_and_keeps_it_online() {
    let fixture = fixture("check", 30_000, false);
    let disk = fixture.disk.clone();
    std::thread::sleep(Duration::from_millis(3));
    let started = tokio::time::Instant::now();
    disk.monitor_tick("probe", Duration::ZERO).await;
    assert!(started.elapsed() <= Duration::from_millis(1001), "the checks of drives are staggered by less than a second");
    assert!(!disk.health.is_faulty());
    assert_eq!(std::fs::read(tmp_dir(&fixture).join("probe")).unwrap().len(), 2049);
}

#[tokio::test(start_paused = true)]
async fn a_failing_write_of_the_probe_is_no_reason_to_go_offline_unless_the_drive_fails() {
    let fixture = fixture("probewrite", 30_000, false);
    let disk = fixture.disk.clone();
    std::fs::remove_dir_all(tmp_dir(&fixture)).unwrap();
    std::fs::write(tmp_dir(&fixture), b"in the way").unwrap();
    disk.probe_write_read("probe").await;
    assert!(!disk.health.is_faulty(), "a refused write that is no I/O error is not a failing drive");

    let io_error: Error = std::io::Error::from_raw_os_error(libc::EIO).into();
    disk.offline_if_faulty("probe", "read", io_error);
    assert!(disk.health.is_faulty(), "an I/O error of the probe takes the drive offline");
}

#[tokio::test(start_paused = true)]
async fn a_probe_that_outlasts_the_drive_deadline_takes_the_drive_offline() {
    let fixture = fixture("watchdog", 10, false);
    let disk = fixture.disk.clone();
    let hung = disk.disk_ctx.child();
    disk.spawn_offline_watchdog(hung, "probe");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(disk.health.is_faulty());

    // Another wrapper on the same drive: a probe that finishes in time disarms its watchdog.
    let healthy = new_xl_storage_disk_id_check(fixture.disk.storage.clone(), false);
    let finished = healthy.disk_ctx.child();
    healthy.spawn_offline_watchdog(finished.clone(), "probe");
    finished.cancel();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!healthy.health.is_faulty());
}

#[tokio::test(start_paused = true)]
async fn the_monitor_of_a_drive_checks_it_while_it_is_open_and_stops_with_it() {
    let fixture = fixture("monitor", 5, true);
    let disk = fixture.disk.clone();
    std::thread::sleep(Duration::from_millis(10));
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!disk.health.is_faulty());
    let probes = std::fs::read_dir(tmp_dir(&fixture)).unwrap().filter(|entry| entry.as_ref().is_ok_and(|entry| entry.file_name().len() == 36)).count();
    assert_eq!(probes, 1, "the monitor wrote its probe file");
    disk.disk_ctx.cancel();
    tokio::time::sleep(Duration::from_secs(5)).await;
}
