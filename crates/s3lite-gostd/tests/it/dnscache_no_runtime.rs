//! The caching resolver must not need a tokio runtime: `tokio::net::lookup_host` panics ("no reactor running") when a
//! lookup is driven outside one, which hit library callers and plain `#[test]`s (`getHostIP`).
use s3lite_gostd::vendor::dnscache::Resolver;
use tokio_util::sync::CancellationToken;

#[test]
fn a_lookup_driven_without_any_runtime_resolves_localhost() {
    let r = Resolver::default();
    let ips = futures::executor::block_on(r.LookupHost(CancellationToken::new(), "localhost")).expect("lookup");
    assert!(ips.iter().any(|ip| ip == "127.0.0.1" || ip == "::1"), "{ips:?}");
    let again = futures::executor::block_on(r.LookupHost(CancellationToken::new(), "localhost")).unwrap();
    assert_eq!(ips, again, "the second answer comes from the cache");
}

#[test]
fn a_failing_lookup_without_a_runtime_is_an_error_not_a_panic() {
    let r = Resolver::default();
    assert!(futures::executor::block_on(r.LookupHost(CancellationToken::new(), "no-such-host.invalid")).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lookup_inside_a_runtime_does_not_block_a_worker() {
    let r = Resolver::default();
    let ips = r.LookupHost(CancellationToken::new(), "localhost").await.expect("lookup");
    assert!(!ips.is_empty());
}
