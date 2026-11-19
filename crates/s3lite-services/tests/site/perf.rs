//! The performance tests of a site: drives, objects and the network between the sites.
use crate::fixture::{Linked, linked, system};
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::DriveSpeedTestOpts;
use s3lite_services::cmd::{FORMAT_CONFIG_FILE, SpeedTestOpts, drive_speed_test, netperf, object_speed_test};
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY};
use s3lite_testkit::site_pair::SiteNode;
use std::path::PathBuf;
use std::time::Duration;

fn drives(site: &SiteNode) -> Vec<PathBuf> {
    site.server.app.rt.endpoints.read().local_disks_paths().iter().map(PathBuf::from).collect()
}

fn small_files() -> DriveSpeedTestOpts {
    DriveSpeedTestOpts { serial: false, block_size: 4096, file_size: 65_536, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_formatted_drive_is_benchmarked() {
    let site = SiteNode::start("perf-drives").await;
    let result = drive_speed_test(site.server.app, &Ctx::background(), small_files()).await;
    assert_eq!(result.drive_perf.len(), 4);
    assert!(result.error.is_empty(), "{result:?}");
    assert!(result.drive_perf.iter().all(|drive| drive.error.is_empty() && drive.write_throughput > 0 && drive.read_throughput > 0), "{result:?}");
    let serial = drive_speed_test(site.server.app, &Ctx::background(), DriveSpeedTestOpts { serial: true, ..small_files() }).await;
    assert_eq!(serial.drive_perf.len(), 4);
    assert!(result.endpoint.starts_with("http://"), "{}", result.endpoint);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_default_sizes_are_used_when_none_are_given() {
    let site = SiteNode::start("perf-default").await;
    let options = DriveSpeedTestOpts { serial: true, file_size: 8 << 20, ..Default::default() };
    let result = drive_speed_test(site.server.app, &Ctx::background(), options).await;
    assert!(result.drive_perf.iter().all(|drive| drive.error.is_empty() && drive.write_throughput > 0), "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_is_not_formatted_is_reported_as_faulty_and_a_broken_one_with_its_error() {
    let site = SiteNode::start("perf-faulty").await;
    let paths = drives(&site);
    let meta = site.server.app.rt.sys_dirs().meta().to_string();
    std::fs::remove_file(paths[0].join(&meta).join(FORMAT_CONFIG_FILE)).unwrap();
    let tmp = site.server.app.rt.sys_dirs().tmp().to_string();
    std::fs::remove_dir_all(paths[1].join(&tmp)).unwrap();
    let result = drive_speed_test(site.server.app, &Ctx::background(), small_files()).await;
    let by_path = |path: &PathBuf| result.drive_perf.iter().find(|drive| drive.path == path.to_str().unwrap()).unwrap();
    assert!(!by_path(&paths[0]).error.is_empty() && by_path(&paths[0]).write_throughput == 0, "{result:?}");
    assert!(!by_path(&paths[1]).error.is_empty(), "{result:?}");
    assert!(by_path(&paths[2]).error.is_empty() && by_path(&paths[3]).error.is_empty(), "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_canceled_drive_test_says_so() {
    let site = SiteNode::start("perf-canceled").await;
    let ctx = Ctx::background().child();
    ctx.cancel();
    let result = drive_speed_test(site.server.app, &ctx, DriveSpeedTestOpts { serial: true, ..small_files() }).await;
    assert_eq!(result.error, "context canceled");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_test_of_a_single_site_sends_nothing() {
    let site = SiteNode::start("perf-net-alone").await;
    let result = netperf(site.server.app, &Ctx::background(), Duration::from_secs(1)).await;
    assert_eq!((result.tx, result.rx), (0, 0));
    assert!(result.error.is_empty(), "{result:?}");
}

fn object_options(duration: Duration, autotune: bool) -> SpeedTestOpts {
    let creds = s3lite_services::internal::auth::Credentials { access_key: ROOT_ACCESS_KEY.to_string(), secret_key: ROOT_SECRET_KEY.to_string(), ..Default::default() };
    SpeedTestOpts { object_size: 4096, concurrency_start: 2, concurrency: 2, duration, autotune, bucket_name: "speed".to_string(), creds, ..Default::default() }
}

async fn run_object_test(site: &SiteNode, options: SpeedTestOpts) -> Vec<s3lite_services::admin_types::SpeedTestResult> {
    let mut receiver = object_speed_test(site.server.app, &Ctx::background(), options);
    let mut results = Vec::new();
    while let Some(result) = receiver.recv().await {
        results.push(result);
    }
    results
}

#[tokio::test(flavor = "multi_thread")]
async fn the_object_speed_test_reports_what_it_wrote_and_read() {
    let site = SiteNode::start("perf-objects").await;
    site.aim_local_s3_client_here();
    let results = run_object_test(&site, object_options(Duration::from_secs(1), false)).await;
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!((result.size, result.concurrent), (4096, 2));
    assert!(result.put_stats.throughput_per_sec > 0 && result.get_stats.throughput_per_sec > 0, "{result:?}");
    assert!(result.put_stats.servers.iter().all(|server| server.err.is_empty()), "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_autotuned_object_speed_test_raises_the_concurrency_while_the_throughput_grows() {
    let site = SiteNode::start("perf-tune").await;
    site.aim_local_s3_client_here();
    let results = run_object_test(&site, object_options(Duration::from_secs(1), true)).await;
    assert!(!results.is_empty());
    assert!(results.windows(2).all(|pair| pair[1].concurrent > pair[0].concurrent), "{results:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_object_speed_test_reports_the_failure_of_the_server() {
    let site = SiteNode::start("perf-failing").await;
    site.aim_local_s3_client_here();
    site.go_down();
    let results = run_object_test(&site, object_options(Duration::from_secs(1), false)).await;
    let result = results.last().unwrap();
    assert!(result.put_stats.servers.iter().any(|server| !server.err.is_empty()), "{result:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_network_between_two_sites_is_measured_from_both_sides() {
    let Linked { first, second, .. } = linked("perf-sites").await;
    let result = system(&first).netperf(Duration::from_secs(1)).await.unwrap();
    assert_eq!(result.node_results.len(), 2);
    let remote = result.node_results.iter().find(|node| node.endpoint == second.endpoint()).expect("the result of the peer");
    assert!(remote.error.is_empty(), "{remote:?}");
    let local = result.node_results.iter().find(|node| node.endpoint == first.endpoint()).expect("the result of this site");
    assert!(local.tx > 0, "{local:?}");
}
