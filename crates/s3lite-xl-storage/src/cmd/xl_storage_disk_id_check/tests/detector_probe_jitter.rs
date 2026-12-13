use super::*;

#[tokio::test(start_paused = true)]
async fn detector_a_check_takes_less_than_a_second_of_the_paused_clock() {
    let fixture = fixture("jitter", 30_000, false);
    let disk = fixture.disk.clone();
    let (mut longest, mut checks) = (Duration::ZERO, 0);
    // The jitter is above 999 ms in one check of a thousand.
    while longest < Duration::from_secs(1) && checks < 20_000 {
        let started = tokio::time::Instant::now();
        disk.monitor_tick("probe", Duration::ZERO).await;
        longest = longest.max(started.elapsed());
        checks += 1;
    }
    assert!(!disk.health.is_faulty());
    assert!(longest < Duration::from_secs(1), "check {checks} took {longest:?}");
}

#[tokio::test(start_paused = true)]
async fn detector_the_longest_jitter_fits_a_second_and_a_timer_tick() {
    let started = tokio::time::Instant::now();
    tokio::time::sleep(Duration::from_nanos(999_999_999)).await;
    assert!(started.elapsed() <= Duration::from_millis(1001), "{:?}", started.elapsed());
}
