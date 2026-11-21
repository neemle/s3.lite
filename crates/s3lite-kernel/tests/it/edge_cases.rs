//! Rules that only show up on unusual input: the contract tests of the other files reach the usual paths, these
//! reach the remaining decisions (one test per rule, named after the rule).
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::cachevalue::{new, new_from_func, AsyncUpdateFn, Opts};
use s3lite_kernel::domain::kernel::{amztime, net, parse, pathx};
use s3lite_kernel::internal::bucket::bandwidth::new_bucket_measurement;
use s3lite_kernel::internal::ioutil::{io_pipe, os_same_file, IoPipeWriter};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn a_zone_name_in_an_http_date_must_not_be_empty() {
    assert_eq!(amztime::parse_text("Sun, 30 Aug 2015 12:36:00 ").unwrap_err().to_string(), "malformed date");
}

#[test]
fn a_boolean_error_names_the_rejected_text() {
    assert_eq!(parse::parse_bool("maybe").unwrap_err().to_string(), "invalid boolean value \"maybe\"");
}

#[test]
fn a_path_relative_to_itself_is_dot() {
    assert_eq!(pathx::rel("/a/b", "/a/b").unwrap(), ".");
}

#[test]
fn a_measurement_ignores_an_end_time_before_its_start() {
    let later = Instant::now() + Duration::from_secs(5);
    let measurement = new_bucket_measurement(later);
    measurement.increment_bytes(100);
    measurement.update_exponential_moving_average(Instant::now());
    assert_eq!(measurement.get_exp_moving_avg_bytes_per_second(), 0.0);
}

#[test]
fn only_a_lone_trailing_question_mark_forces_an_empty_query() {
    let url = net::parse_go_url("http://host/path??").unwrap();
    assert!(!url.force_query);
    assert_eq!(url.raw_query, "?");
}

#[test]
fn a_scheme_without_an_authority_is_not_split_into_user_and_host() {
    assert!(net::parse_go_url("mailto:user@example.com").is_ok());
    assert!(net::parse_go_url("file:/tmp/data").unwrap().omit_host);
}

#[tokio::test]
async fn a_refused_connection_is_a_down_host_and_a_slow_peer_is_a_timeout() {
    let refused = reqwest::Client::new().get("http://127.0.0.1:1/").send().await.unwrap_err();
    assert!(net::is_network_or_host_down(&anyhow::Error::new(refused), true));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let silent_peer = tokio::spawn(async move {
        let _connection = listener.accept().await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
    });
    let client = reqwest::Client::builder().timeout(Duration::from_millis(100)).build().unwrap();
    let slow = client.get(format!("http://{address}/")).send().await.unwrap_err();
    assert!(slow.is_timeout());
    let slow = anyhow::Error::new(slow);
    assert!(!net::is_network_or_host_down(&slow, true), "a timeout is expected, not a down host");
    assert!(net::is_network_or_host_down(&slow, false));
    silent_peer.abort();
}

#[test]
fn files_on_different_devices_are_never_the_same_file() {
    let root = std::fs::metadata("/").unwrap();
    let procfs = std::fs::metadata("/proc").unwrap();
    assert!(!os_same_file(&root, &procfs));
}

#[test]
fn a_value_that_is_too_old_for_no_wait_is_refreshed_before_it_is_returned() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let cache = new_from_func(
        Duration::from_millis(20),
        Opts { return_last_good: false, no_wait: true },
        Arc::new(move || Ok(counter.fetch_add(1, Ordering::SeqCst) + 1)),
    );
    assert_eq!(cache.get_value().unwrap(), 1);
    std::thread::sleep(Duration::from_millis(80)); // older than twice the ttl
    assert_eq!(cache.get_value().unwrap(), 2, "refreshed in the foreground, not served stale");
}

#[test]
fn a_caller_that_waited_for_the_update_lock_uses_the_fresh_value() {
    let calls = Arc::new(AtomicUsize::new(0));
    let (started_sender, started) = std::sync::mpsc::channel::<()>();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let released = parking_lot::Mutex::new(released);
    let counter = calls.clone();
    let cache = new_from_func(
        Duration::from_secs(60),
        Opts::default(),
        Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            started_sender.send(()).unwrap();
            released.lock().recv().unwrap();
            Ok(7usize)
        }),
    );
    let first = {
        let cache = cache.clone();
        std::thread::spawn(move || cache.get_value().unwrap())
    };
    started.recv().unwrap(); // the first caller is inside the update function
    let second = {
        let cache = cache.clone();
        std::thread::spawn(move || cache.get_value().unwrap())
    };
    std::thread::sleep(Duration::from_millis(100)); // the second caller waits for the update lock
    release.send(()).unwrap();
    assert_eq!((first.join().unwrap(), second.join().unwrap()), (7, 7));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one update served both callers");
}

#[tokio::test]
async fn an_async_error_without_last_good_is_returned_whatever_the_options() {
    let failing: AsyncUpdateFn<usize> = Arc::new(|| Box::pin(async { Err(anyhow!("source down")) }));
    let cache = new::<usize>();
    cache.init_once_async(Duration::from_secs(60), Opts::default(), failing);
    assert_eq!(cache.get_async().await.unwrap_err().to_string(), "source down");
}

type WriteHandle = std::thread::JoinHandle<std::io::Result<usize>>;

fn spawn_write(writer: &Arc<IoPipeWriter>, bytes: &'static [u8]) -> WriteHandle {
    let writer = writer.clone();
    std::thread::spawn(move || writer.write_from(bytes))
}

/// Starts two writers on the pipe; the second one has to wait for the first one's data.
fn spawn_two_writers(writer: &Arc<IoPipeWriter>) -> (WriteHandle, WriteHandle) {
    let first = spawn_write(writer, b"one");
    std::thread::sleep(Duration::from_millis(60));
    let second = spawn_write(writer, b"two");
    std::thread::sleep(Duration::from_millis(60));
    (first, second)
}

#[test]
fn a_pending_writer_fails_when_the_reader_closes_or_the_writer_is_closed_under_it() {
    // reader side: the second writer waits for the first one's data, then the reader goes away
    let (reader, writer) = io_pipe();
    let writer = Arc::new(writer);
    let (first, second) = spawn_two_writers(&writer);
    reader.close_with_error(Some(anyhow!("reader gone"))).unwrap();
    assert_eq!(second.join().unwrap().unwrap_err().to_string(), "reader gone");
    assert_eq!(first.join().unwrap().unwrap_err().to_string(), "reader gone");

    // writer side: the second writer waits, the pipe is closed from the writer end
    let (reader, writer) = io_pipe();
    let writer = Arc::new(writer);
    let (first, second) = spawn_two_writers(&writer);
    writer.close().unwrap();
    assert_eq!(second.join().unwrap().unwrap_err().to_string(), "io: read/write on closed pipe");
    let mut buffer = [0u8; 8];
    assert_eq!(reader.read_into(&mut buffer).unwrap(), 3, "the data of the first writer is still delivered");
    assert_eq!(first.join().unwrap().unwrap(), 3);
}

#[test]
fn joining_path_elements_cleans_them_and_keeps_a_trailing_slash() {
    use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};
    assert_eq!(path_join(&["a", "b"]), "a/b");
    assert_eq!(path_join(&["a", "", "b"]), "a/b");
    assert_eq!(path_join(&["a/", "b/"]), "a/b/");
    assert_eq!(path_join(&["a", "../b"]), "b");
    assert_eq!(path_join(&["", "x"]), "x");
    assert_eq!(path_join(&["", ""]), ".");
    assert_eq!(path_join(&[]), ".");
    assert!(has_suffix_byte("a/", b'/'));
    assert!(!has_suffix_byte("a", b'/'));
    assert!(!has_suffix_byte("", b'/'));
}

#[test]
fn a_domain_name_has_labels_of_one_to_sixty_three_bytes_and_at_most_256_packed() {
    use s3lite_kernel::domain::kernel::hostaddr::is_domain_name;
    assert!(is_domain_name("example.com"));
    assert!(is_domain_name("example.com."), "the trailing dot of a fully qualified name");
    assert!(is_domain_name("."), "the root");
    assert!(is_domain_name(&"a".repeat(63)));
    assert!(!is_domain_name(&"a".repeat(64)));
    assert!(!is_domain_name("a..b"), "an empty label");
    assert!(!is_domain_name(".a"));
    let long = vec!["a".repeat(63); 5].join(".");
    assert!(!is_domain_name(&long), "more than 256 bytes packed");
}

#[test]
fn a_duration_of_the_batch_jobs_prints_converts_and_round_trips() {
    use s3lite_kernel::domain::kernel::xtime::Duration as BatchDuration;
    let duration = BatchDuration::from(Duration::from_secs(90));
    assert_eq!(format!("{duration}"), duration.string());
    assert_eq!(format!("{duration:?}"), duration.string());
    assert_eq!(Duration::from(duration), Duration::from_secs(90));
    let json = serde_json::to_string(&duration).unwrap();
    assert_eq!(json, format!("\"{}\"", duration.string()));
    assert_eq!(serde_json::from_str::<BatchDuration>(&json).unwrap(), duration);
    assert_eq!(serde_json::from_str::<BatchDuration>("1500").unwrap(), BatchDuration::from(Duration::from_nanos(1500)));
    assert!(serde_json::from_str::<BatchDuration>("\"soon\"").is_err());
    assert!(serde_json::from_str::<BatchDuration>("[1]").is_err(), "neither a text nor a number");
}

#[test]
fn json_in_go_spelling_reports_truncated_input_in_the_texts_of_go() {
    use s3lite_kernel::domain::kernel::gojson;
    assert_eq!(gojson::from_slice::<Vec<u8>>(b"[1,2").unwrap_err().to_string(), "unexpected end of JSON input");
    assert_eq!(gojson::from_slice::<Vec<u8>>(b"[1,2]").unwrap(), vec![1, 2]);
    assert_eq!(gojson::from_slice::<Vec<u8>>(b"").unwrap_err().to_string(), "unexpected end of JSON input");
    assert!(gojson::from_slice::<Vec<u8>>(b"not json").unwrap_err().to_string().contains("expected"));
}

#[test]
fn the_server_context_ends_when_the_shutdown_is_requested() {
    use s3lite_kernel::domain::kernel::global_context::{cancel_global_context, GLOBAL_CONTEXT};
    assert!(GLOBAL_CONTEXT.err().is_none());
    cancel_global_context();
    assert!(GLOBAL_CONTEXT.err().is_some());
}

#[test]
fn an_empty_text_is_the_default_host_and_url() {
    let host: net::Host = serde_json::from_str("\"\"").unwrap();
    assert_eq!(host, net::Host::default());
    let url: net::URL = serde_json::from_str("\"\"").unwrap();
    assert_eq!(url, net::URL::default());
    let url: net::URL = serde_json::from_str("\"http://example.com/p?q=1\"").unwrap();
    assert_eq!(url.host, "example.com");
}

#[test]
fn only_the_upstream_spelling_is_upstream() {
    use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
    assert!(MetaPrefix::Upstream.is_upstream());
    assert!(!MetaPrefix::S3lite.is_upstream());
}

#[test]
fn the_os_hands_out_a_free_port() {
    let port = net::get_free_port().unwrap();
    assert!(port.0 > 0);
}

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

/// A writer that accepts `budget` writes and fails the next one.
struct FailingWriter {
    budget: usize,
}

impl std::io::Write for FailingWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        if self.budget == 0 {
            return Err(std::io::Error::other("sink failed"));
        }
        self.budget -= 1;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A value that serializes to a text with a character Go escapes, or refuses to.
struct Flaky {
    refuses: bool,
}

impl serde::Serialize for Flaky {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.refuses {
            return Err(serde::ser::Error::custom("no way"));
        }
        serializer.serialize_str("a<b")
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
