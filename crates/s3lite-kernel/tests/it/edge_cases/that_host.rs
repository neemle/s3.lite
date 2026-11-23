use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{AsyncUpdateFn, Opts, new, new_from_func};
use s3lite_kernel::domain::kernel::{amztime, net, parse, pathx};
use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
use s3lite_kernel::internal::ioutil::{IoPipeWriter, io_pipe, os_same_file};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use crate::edge_cases::failing_writer::FailingWriter;
use crate::edge_cases::flaky::Flaky;

#[test]
fn object_paths_split_into_bucket_and_prefix() {
    use s3lite_kernel::domain::kernel::objnames::{path2_bucket_object, path2_bucket_object_with_base_path, path_clean, retain_slash};
    assert_eq!(retain_slash("dir"), "dir/");
    assert_eq!(retain_slash("dir/"), "dir/");
    assert_eq!(retain_slash(""), "");
    assert_eq!(path2_bucket_object("/bucket/dir/object"), ("bucket".to_string(), "dir/object".to_string()));
    assert_eq!(path2_bucket_object("bucket"), ("bucket".to_string(), String::new()));
    assert_eq!(path2_bucket_object_with_base_path("/base", "/base/bucket/object"), ("bucket".to_string(), "object".to_string()));
    assert_eq!(path2_bucket_object_with_base_path("/base", "/other/bucket"), ("other".to_string(), "bucket".to_string()));
    assert_eq!(path_clean(""), "");
    assert_eq!(path_clean("."), "");
    assert_eq!(path_clean("a//b/../c"), "a/c");
}

#[test]
fn a_measurement_without_a_start_begins_with_the_first_update() {
    let measurement = s3lite_kernel::internal::bucket::bandwidth::BucketMeasurement::default();
    measurement.increment_bytes(100);
    measurement.update_exponential_moving_average(Instant::now());
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 0.0);
}

#[tokio::test]
async fn the_report_skips_buckets_that_are_not_selected_and_the_average_keeps_running() {
    use s3lite_kernel::internal::bucket::bandwidth::{new_monitor, select_buckets, BucketOptions};
    use tokio_util::sync::CancellationToken;
    let ctx = CancellationToken::new();
    let monitor = new_monitor(ctx.clone(), 1);
    let options = BucketOptions { name: "photos".into(), replication_arn: "arn".into() };
    monitor.init(&options);
    monitor.set_bandwidth_limit("photos", "arn", 1_000_000);
    assert!(monitor.get_report(&select_buckets(vec!["docs".to_string()])).bucket_stats.is_empty());
    assert!(monitor.get_report(&select_buckets(vec!["photos".to_string()])).bucket_stats.contains_key(&options));

    // a second tracking loop (a restart after a panic) finds the ticker taken and starts its own
    let again = {
        let monitor = monitor.clone();
        tokio::spawn(async move { monitor.track_ewma().await })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    ctx.cancel();
    again.await.unwrap();
}

#[test]
fn addresses_are_ordered_for_display_with_the_loopback_last() {
    use s3lite_kernel::domain::kernel::hostaddr::{ip_to4, sort_i_ps};
    let sorted = sort_i_ps(vec!["10.0.0.1".into(), "127.0.0.1".into(), "10.0.0.7".into(), "some-host".into(), "10.0.0.7".into()]);
    assert_eq!(sorted, vec!["some-host", "10.0.0.7", "10.0.0.7", "10.0.0.1", "127.0.0.1"]);
    assert_eq!(sort_i_ps(vec!["10.0.0.1".into()]), vec!["10.0.0.1"]);
    assert_eq!(ip_to4(&"10.1.2.3".parse().unwrap()), Some([10, 1, 2, 3]));
    assert_eq!(ip_to4(&"::ffff:10.1.2.3".parse().unwrap()), Some([10, 1, 2, 3]));
    assert_eq!(ip_to4(&"2001:db8::1".parse().unwrap()), None);
}

#[tokio::test]
async fn the_process_wide_dns_cache_answers_literals_without_a_lookup() {
    use s3lite_kernel::domain::kernel::hostaddr::GLOBAL_DNS_CACHE;
    assert_eq!(GLOBAL_DNS_CACHE.lookup_host("192.0.2.9").await.unwrap(), vec!["192.0.2.9"]);
}

#[test]
fn hosts_and_urls_print_serialize_and_parse_from_their_text() {
    let host = net::parse_host("example.com:9000").unwrap();
    assert_eq!(format!("{host}"), "example.com:9000");
    assert_eq!(serde_json::to_string(&host).unwrap(), "\"example.com:9000\"");
    assert_eq!(serde_json::from_str::<net::Host>("\"example.com:9000\"").unwrap(), host);
    assert!(serde_json::from_str::<net::Host>("\"bad host\"").is_err());

    let url: net::URL = "http://example.com/p?q=1".parse().unwrap();
    assert_eq!(format!("{url}"), url.string());
    assert_eq!(serde_json::to_string(&url).unwrap(), format!("\"{}\"", url.string()));
    assert!("http://\u{0}".parse::<net::URL>().is_err());
}

#[test]
fn a_url_prints_its_authority_only_when_it_has_one() {
    for text in ["/a/b", "file:///tmp/x", "http://user@/path"] {
        assert_eq!(net::parse_go_url(text).unwrap().string(), text, "{text}");
    }
}

#[tokio::test]
async fn a_request_that_cannot_be_sent_is_not_a_down_host_and_a_missing_host_is() {
    let invalid = reqwest::Client::new().get("not a url").send().await.unwrap_err();
    assert!(!net::is_network_or_host_down(&anyhow::Error::new(invalid), false));
    let missing = reqwest::Client::new().get("http://no-such-host.invalid/").send().await.unwrap_err();
    assert!(net::is_network_or_host_down(&anyhow::Error::new(missing), false));
}

#[test]
fn only_a_scheme_with_a_rooted_remainder_leaves_the_host_out() {
    for (text, omitted) in [("file:/tmp/data", true), ("file:data", false), ("/tmp/data", false), ("///tmp/data", false)] {
        assert_eq!(net::parse_go_url(text).unwrap().omit_host, omitted, "{text}");
    }
    assert_eq!(net::parse_go_url("///tmp/data").unwrap().path, "///tmp/data");
}

#[test]
fn a_url_that_omits_its_host_still_prints_the_host_or_the_user_it_has() {
    assert_eq!(net::URL { host: "server".to_string(), ..Default::default() }.string(), "//server");
    let with_user = net::parse_go_url("//user@/x").unwrap();
    assert_eq!(with_user.string(), "//user@/x");

    let mut hidden_host = net::parse_go_url("file:/x").unwrap();
    assert_eq!(hidden_host.string(), "file:/x");
    hidden_host.host = "server".to_string();
    assert_eq!(hidden_host.string(), "file://server/x", "a host that is there is printed even when the host was omitted");

    let mut hidden_user = net::parse_go_url("//user@/x").unwrap();
    hidden_user.scheme = "file".to_string();
    hidden_user.omit_host = true;
    assert_eq!(hidden_user.string(), "file://user@/x", "a user keeps the authority");
}

#[test]
fn a_bracket_that_is_not_closed_stays_part_of_the_host() {
    let url = net::URL { host: "[abc".to_string(), ..Default::default() };
    assert_eq!(url.hostname(), "[abc");
    let closed = net::URL { host: "[::1]:9000".to_string(), ..Default::default() };
    assert_eq!((closed.hostname().as_str(), closed.port().as_str()), ("::1", "9000"));
}

#[test]
fn a_writer_that_waits_for_the_previous_bytes_fails_when_the_reader_closes() {
    let (reader, writer) = io_pipe();
    let writer = Arc::new(writer);
    let writers: Vec<_> = [b"one", b"two"]
        .into_iter()
        .map(|bytes| {
            let writer = writer.clone();
            std::thread::spawn(move || writer.write_from(bytes))
        })
        .collect();
    std::thread::sleep(Duration::from_millis(200));
    reader.close().unwrap();
    for handle in writers {
        let error = handle.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
    }
}

#[test]
fn go_json_marshal_reports_every_failing_write_and_a_failing_value() {
    use s3lite_kernel::domain::kernel::gojson;
    // every write of the text can be the one that fails: the opening quote, each piece before an escape, each escape, the tail, the closing quote
    let text = "a<b>c&d\u{2028}e\u{2029}f";
    for budget in 0..13 {
        let error = gojson::to_writer(FailingWriter { budget }, text).unwrap_err();
        assert!(error.to_string().contains("sink failed"), "{budget}: {error}");
    }
    gojson::to_writer(FailingWriter { budget: 13 }, text).unwrap();
    assert_eq!(gojson::to_vec("a<b&\u{2028}").unwrap(), br#""a\u003cb\u0026\u2028""#);
    assert_eq!(gojson::to_vec(&Flaky { refuses: false }).unwrap(), br#""a\u003cb""#);
    assert_eq!(gojson::to_vec(&Flaky { refuses: true }).unwrap_err().to_string(), "no way");
}
