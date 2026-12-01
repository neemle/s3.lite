use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn a_queued_dns_lookup_keeps_the_hostname_after_the_caller_releases_it() {
    let host = String::from("archive.example");
    let lookup = blocking_lookup(&host, Arc::new(|name| {
        assert_eq!(name, "archive.example");
        Ok(vec![SocketAddr::from(([192, 0, 2, 10], 0))])
    }));
    drop(host);

    assert_eq!(lookup().unwrap(), [SocketAddr::from(([192, 0, 2, 10], 0))]);
}

#[tokio::test]
async fn a_lookup_that_is_not_finished_in_time_is_a_timeout() {
    let slow = || {
        std::thread::sleep(Duration::from_millis(300));
        Ok(Vec::new())
    };
    let error = run_lookup(Duration::from_millis(20), Box::new(slow)).await.unwrap_err();
    assert!(error.downcast_ref::<tokio::time::error::Elapsed>().is_some(), "{error}");
}

#[tokio::test]
async fn a_lookup_that_panics_or_fails_is_an_error_and_a_good_one_answers() {
    let address = std::net::SocketAddr::from(([10, 1, 2, 3], 0));
    assert_eq!(run_lookup(Duration::from_secs(5), Box::new(move || Ok(vec![address]))).await.unwrap(), vec![address]);
    let failing = || Err(std::io::Error::other("no resolver"));
    assert_eq!(run_lookup(Duration::from_secs(5), Box::new(failing)).await.unwrap_err().to_string(), "no resolver");
    let panicking = || -> std::io::Result<Vec<std::net::SocketAddr>> { panic!("resolver crashed") };
    assert!(run_lookup(Duration::from_secs(5), Box::new(panicking)).await.is_err());
}

#[test]
fn without_a_runtime_the_lookup_runs_on_the_calling_thread() {
    let address = std::net::SocketAddr::from(([10, 1, 2, 3], 0));
    let answer = futures::executor::block_on(run_lookup(Duration::from_secs(5), Box::new(move || Ok(vec![address]))));
    assert_eq!(answer.unwrap(), vec![address]);
    let failed = futures::executor::block_on(run_lookup(Duration::from_secs(5), Box::new(|| Err(std::io::Error::other("no resolver")))));
    assert_eq!(failed.unwrap_err().to_string(), "no resolver");
}

#[tokio::test]
async fn the_dns_cache_bypasses_literals_deduplicates_answers_and_refreshes_names() {
    const HOST: &str = "archive.example";
    let calls = AtomicUsize::new(0);
    let cache = DnsCache::with_lookup(Duration::from_secs(5), Arc::new(move |host| {
        assert_eq!(host, HOST);
        let first = calls.fetch_add(1, Ordering::Relaxed) == 0;
        let initial = SocketAddr::from(([192, 0, 2, 11], 0));
        let replacement = SocketAddr::from(([192, 0, 2, 12], 0));
        let ipv6 = SocketAddr::new("2001:db8::11".parse().unwrap(), 0);
        Ok(if first { vec![initial, ipv6, initial] } else { vec![replacement] })
    }));
    assert_eq!(DnsCache::new(Duration::from_secs(5)).lookup_host("192.0.2.20").await.unwrap(), ["192.0.2.20"]);
    assert_eq!(cache.lookup_host("2001:DB8::20").await.unwrap(), ["2001:db8::20"]);
    assert_eq!(cache.lookup_host(HOST).await.unwrap(), ["192.0.2.11", "2001:db8::11"]);
    assert_eq!(cache.lookup_host(HOST).await.unwrap(), ["192.0.2.11", "2001:db8::11"]);
    cache.refresh().await;
    assert_eq!(cache.lookup_host(HOST).await.unwrap(), ["192.0.2.12"]);
}

#[tokio::test]
async fn a_failed_lookup_can_be_retried_and_a_failed_refresh_keeps_the_previous_answer() {
    const HOST: &str = "replica.example";
    let calls = AtomicUsize::new(0);
    let cache = DnsCache::with_lookup(Duration::from_secs(5), Arc::new(move |host| {
        assert_eq!(host, HOST);
        let attempt = calls.fetch_add(1, Ordering::Relaxed);
        match attempt {
            1 => Ok(vec![SocketAddr::from(([192, 0, 2, 13], 0))]),
            _ => Err(std::io::Error::other("temporary failure in name resolution")),
        }
    }));
    assert_eq!(cache.lookup_host(HOST).await.unwrap_err().to_string(), "temporary failure in name resolution");
    assert_eq!(cache.lookup_host(HOST).await.unwrap(), ["192.0.2.13"]);
    cache.refresh().await;
    assert_eq!(cache.lookup_host(HOST).await.unwrap(), ["192.0.2.13"]);
}

#[test]
fn the_dns_cache_resolves_without_any_tokio_runtime() {
    const HOST: &str = "replica.example";
    let test_thread = std::thread::current().id();
    let cache = DnsCache::with_lookup(Duration::from_secs(5), Arc::new(move |host| {
        assert_eq!(host, HOST);
        assert_eq!(std::thread::current().id(), test_thread);
        Ok(vec![SocketAddr::from(([192, 0, 2, 13], 0))])
    }));
    assert_eq!(futures::executor::block_on(cache.lookup_host(HOST)).unwrap(), ["192.0.2.13"]);
}

#[test]
fn is_host_ip_accepts_literals_with_port_and_zone() {
    assert!(is_host_ip("127.0.0.1"));
    assert!(is_host_ip("127.0.0.1:9000"));
    assert!(is_host_ip("::1"));
    assert!(is_host_ip("[fe80::1%eth0]:9000"));
    assert!(!is_host_ip("localhost"));
    assert!(!is_host_ip("example.com:9000"));
}

#[test]
fn sort_ips_prefers_higher_last_octet_and_puts_loopback_last() {
    let got = sort_i_ps(vec!["127.0.0.1".into(), "192.168.1.5".into(), "10.0.0.20".into()]);
    assert_eq!(got, vec!["10.0.0.20", "192.168.1.5", "127.0.0.1"]);
    assert_eq!(sort_i_ps(vec!["only".into()]), vec!["only"]);
}

#[test]
fn sort_ips_keeps_non_ip_entries_first() {
    let got = sort_i_ps(vec!["10.0.0.1".into(), "node-a".into(), "10.0.0.9".into()]);
    assert_eq!(got, vec!["node-a", "10.0.0.9", "10.0.0.1"]);
}

#[test]
fn sort_ips_orders_native_ipv6_addresses_by_last_byte_instead_of_panicking() {
    let got = sort_i_ps(vec!["2001:db8::1".into(), "2001:db8::2".into(), "::1".into()]);
    assert_eq!(got, vec!["2001:db8::2", "2001:db8::1", "::1"]);
}

#[tokio::test]
async fn the_default_cache_asks_the_system_resolver_for_a_name_it_has_never_seen() {
    let cache = DnsCache::new(Duration::from_secs(5));

    let addrs = cache.lookup_host("localhost").await.unwrap();

    assert!(!addrs.is_empty(), "the system resolver answers for localhost");
    assert!(addrs.iter().all(|addr| addr == "127.0.0.1" || addr == "::1"), "{addrs:?}");
    assert_eq!(cache.lookup_host("localhost").await.unwrap(), addrs, "the second lookup comes from the cache");
}
