//! The discovery of which endpoints are local: one run of the locality resolver and the passes of a pool endpoint list.

use crate::cmd::endpoint::endpoint_endpoints::is_assumed_local_pool_endpoint;
use crate::cmd::endpoint::endpoint_endpoints::unify_locality_per_host;
use crate::cmd::endpoint::endpoint_endpoints::wrap_unable_to_resolve_dns;

use std::time::Duration;
use crate::prelude::Error;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::internal::logger;
use super::*;
use std::cell::Cell;

fn endpoint(arg: &str) -> Endpoint {
    new_endpoint(arg).unwrap()
}

fn wrap(endpoint: &Endpoint, error: Error) -> Error {
    anyhow!("{}: {}", endpoint.string(), error)
}

fn orchestrated() -> EndpointCtx<'static> {
    EndpointCtx { orchestrated: true, ..EndpointCtx::default() }
}

#[test]
fn an_endpoint_is_local_when_any_endpoint_of_its_host_is() {
    let mut endpoints = vec![endpoint("http://node1:9000/d1"), endpoint("http://node1:9000/d2"), endpoint("http://node2:9000/d1")];
    endpoints[1].is_local = true;
    unify_locality_per_host(&mut endpoints);
    assert_eq!(endpoints.iter().map(|endpoint| endpoint.is_local).collect::<Vec<_>>(), vec![true, true, false]);
}

#[test]
fn a_pending_termination_signal_interrupts_the_resolution() {
    let pending = || true;
    let interrupted = EndpointCtx { os_signal_pending: &pending, ..EndpointCtx::default() };
    let error = LocalityResolver::new(&interrupted, Duration::ZERO).fail_if_interrupted().unwrap_err();
    assert_eq!(error.to_string(), "The endpoint resolution got interrupted");
    LocalityResolver::new(&EndpointCtx::default(), Duration::ZERO).fail_if_interrupted().unwrap();
}

#[test]
fn only_an_orchestrated_search_without_a_local_endpoint_waits_for_the_tick() {
    let server = orchestrated();
    let mut resolver = LocalityResolver::new(&server, Duration::from_millis(1));
    let first_tick = resolver.next_tick;
    resolver.wait_for_tick_unless_local_found();
    assert!(resolver.next_tick > first_tick, "the wait started the next period");

    resolver.found_local = true;
    let settled = resolver.next_tick;
    resolver.wait_for_tick_unless_local_found();
    assert_eq!(resolver.next_tick, settled, "a local endpoint ends the waiting");

    let plain = EndpointCtx::default();
    let mut direct = LocalityResolver::new(&plain, Duration::from_millis(1));
    let untouched = direct.next_tick;
    direct.wait_for_tick_unless_local_found();
    assert_eq!(direct.next_tick, untouched, "outside an orchestrator there is nothing to wait for");
}

#[test]
fn an_assumed_local_endpoint_is_resolved_without_a_lookup() {
    let server = EndpointCtx::default();
    let mut resolver = LocalityResolver::new(&server, Duration::ZERO);
    let mut remote = endpoint("http://no-such-host.invalid:9000/d1");
    assert!(resolver.resolve(&mut remote, true, wrap).unwrap());
    assert!(remote.is_local);
    assert_eq!((resolver.eps_resolved, resolver.found_local), (1, true));
}

#[test]
fn a_lookup_decides_the_locality_and_a_failed_one_is_an_error_outside_an_orchestrator() {
    let server = EndpointCtx::default();
    let mut resolver = LocalityResolver::new(&server, Duration::ZERO);
    let mut here = endpoint("http://127.0.0.1:9000/d1");
    assert!(resolver.resolve(&mut here, false, wrap).unwrap());
    assert!(here.is_local);
    let mut elsewhere = endpoint("http://203.0.113.7:9000/d1");
    elsewhere.is_local = true;
    assert!(resolver.resolve(&mut elsewhere, false, wrap).unwrap());
    assert!(!elsewhere.is_local);
    assert_eq!(resolver.eps_resolved, 2);

    let mut unresolvable = endpoint("http://no-such-host.invalid:9000/d1");
    assert!(resolver.resolve(&mut unresolvable, false, wrap).is_err());
    assert_eq!(resolver.eps_resolved, 2, "the failed endpoint did not count");
}

#[test]
fn an_orchestrated_lookup_retries_hosts_that_resolve_to_localhost_or_not_at_all() {
    let server = orchestrated();
    let mut resolver = LocalityResolver::new(&server, Duration::ZERO);
    let mut loopback = endpoint("http://localhost:9000/d1");
    assert!(!resolver.resolve(&mut loopback, false, wrap).unwrap(), "localhost is not a valid address of a node yet");
    let mut unresolvable = endpoint("http://no-such-host.invalid:9000/d1");
    assert!(!resolver.resolve(&mut unresolvable, false, wrap).unwrap());
    assert_eq!((resolver.eps_resolved, resolver.found_local), (0, false));
    let mut remote = endpoint("http://203.0.113.7:9000/d1");
    assert!(resolver.resolve(&mut remote, false, wrap).unwrap());
    assert!(!remote.is_local);
}

#[test]
fn a_resolve_failure_is_logged_once_a_second_has_passed() {
    let server = orchestrated();
    let mut resolver = LocalityResolver::new(&server, Duration::ZERO);
    let error = anyhow!("not yet");
    resolver.log_slow_resolve(logger::ReqInfo::default(), &error, "node1");
    resolver.start_time = Timestamp::now() - chrono::Duration::seconds(5);
    resolver.log_slow_resolve(logger::ReqInfo::default(), &error, "node1");
}

#[test]
fn the_search_stops_at_the_first_local_endpoint_and_unifies_the_hosts() {
    let mut local_path = endpoint("/mnt/d1");
    local_path.is_local = false;
    let mut pools = PoolEndpointList(vec![Endpoints(vec![local_path]), Endpoints(vec![endpoint("http://203.0.113.7:9000/d1")])]);
    pools.update_is_local(&EndpointCtx::default(), Duration::ZERO).unwrap();
    assert!(pools[0][0].is_local, "a path endpoint has no host to resolve: it is this server");
    assert!(!pools[1][0].is_local, "the search ended before the second pool");
}

#[test]
fn an_orchestrated_search_waits_for_hosts_and_stops_on_a_signal() {
    let polls = Cell::new(0);
    let signal_after_two_polls = || {
        polls.set(polls.get() + 1);
        polls.get() > 2
    };
    let server = EndpointCtx { orchestrated: true, os_signal_pending: &signal_after_two_polls, ..EndpointCtx::default() };
    let mut pools = PoolEndpointList(vec![Endpoints(vec![endpoint("http://203.0.113.7:9000/d1"), endpoint("http://localhost:9000/d2")])]);
    let error = pools.update_is_local(&server, Duration::ZERO).unwrap_err();
    assert_eq!(error.to_string(), "The endpoint resolution got interrupted");
    assert_eq!(polls.get(), 3, "the remote endpoint was resolved on the first pass and skipped on the second");
}

#[test]
fn an_orchestrated_search_ends_when_every_endpoint_is_resolved() {
    let mut pools = PoolEndpointList(vec![
        Endpoints(vec![endpoint("http://203.0.113.7:9000/d1"), endpoint("http://203.0.113.7:9000/d2")]),
        Endpoints(vec![endpoint("http://203.0.113.8:9000/d1")]),
    ]);
    pools.update_is_local(&orchestrated(), Duration::from_millis(1)).unwrap();
    assert!(pools.iter().flat_map(|endpoints| endpoints.iter()).all(|endpoint| !endpoint.is_local));
}

#[test]
fn assumed_local_endpoints_have_no_host_or_name_the_configured_local_server_of_an_orchestrator() {
    let path = endpoint("/mnt/d1");
    let remote = endpoint("http://203.0.113.7:9000/d1");
    assert!(is_assumed_local_pool_endpoint(&EndpointCtx::default(), &path));
    assert!(!is_assumed_local_pool_endpoint(&EndpointCtx::default(), &remote));
    assert!(!is_assumed_local_pool_endpoint(&orchestrated(), &remote), "no local server is configured");
}

#[test]
fn unresolvable_pool_endpoints_are_reported_with_their_name() {
    let error = wrap_unable_to_resolve_dns(&endpoint("http://node1:9000/d1"), anyhow!("lookup failed"));
    assert_eq!(error.to_string(), "Unable to resolve DNS for http://node1:9000/d1: lookup failed");
}
