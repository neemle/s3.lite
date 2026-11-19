//! The helpers of the services that have no module of their own: the transports to remote targets and peers, the paths the
//! handlers clean, the longest common affix of names, the request info of a call and the mode of the server.
use super::*;
use crate::cmd::*;
use crate::internal::crypto;
use crate::internal::logger;
use crate::prelude::*;
use s3lite_urlkit as url;
use ::http::{HeaderMap, Method, Uri};
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn a_transport_with_a_timeout_waits_that_long_for_response_headers_and_speaks_http_one() {
    let app = AppState::new();
    let transport = new_http_transport_with_timeout(&app.rt, Duration::from_secs(7));
    assert_eq!(transport.response_header_timeout, Duration::from_secs(7));
    assert!(!transport.force_attempt_http2);
    assert!(transport.disable_compression, "the raw stream is what callers want");
    let tls = transport.tls_client_config.as_ref().expect("a TLS client configuration");
    assert_eq!(tls.cipher_suites, crypto::tls_ciphers_backward_compatible());
    assert!(!tls.insecure_skip_verify);
    assert_eq!(DEFAULT_DIAL_TIMEOUT, Duration::from_secs(5));
}

#[test]
fn the_transport_to_a_remote_target_has_no_response_deadline_and_is_shared_by_every_call() {
    let app = AppState::new();
    let transport_of = new_remote_target_http_transport(&app.rt, false);
    let (first, second) = (transport_of(), transport_of());
    assert!(Arc::ptr_eq(&first, &second), "one transport serves all the calls");
    assert_eq!(first.response_header_timeout, Duration::ZERO);
    assert_eq!(first.tls_handshake_timeout, Duration::from_secs(10));
    assert!(!first.force_attempt_http2);
    let tls = first.tls_client_config.as_ref().expect("a TLS client configuration");
    assert!(!tls.insecure_skip_verify);
    assert_eq!(tls.cipher_suites, crypto::tls_ciphers_backward_compatible());
}

#[test]
fn an_insecure_remote_target_transport_skips_the_verification_of_the_certificate() {
    let app = AppState::new();
    let transport = new_remote_target_http_transport(&app.rt, true)();
    assert!(transport.tls_client_config.as_ref().expect("a TLS client configuration").insecure_skip_verify);
}

#[test]
fn a_leading_slash_is_removed_and_a_trailing_one_kept() {
    for (path, trimmed) in [
        ("", ""),
        ("abc", "abc"),
        ("abc/", "abc/"),
        ("/", ""),
        ("/a", "a"),
        ("/a/b", "a/b"),
        ("/a/b/", "a/b/"),
        ("//a//b", "a/b"),
        ("//a//b//", "a/b/"),
        ("/a/./b", "a/b"),
        ("/a/../b/", "b/"),
        ("/a/..", ""),
    ] {
        assert_eq!(trim_leading_slash(path), trimmed, "{path:?}");
    }
}

#[test]
fn a_path_is_unescaped_and_trimmed_and_a_failed_unescape_is_an_error() {
    assert_eq!(unescape_generic("%2Fdir%2F%2Fkey%20x", url::path_unescape).unwrap(), "dir/key x");
    assert_eq!(unescape_generic("plain", url::path_unescape).unwrap(), "plain");
    assert_eq!(unescape_generic("a%2Bb+c", url::path_unescape).unwrap(), "a+b+c");
    assert_eq!(unescape_generic("a%2Bb+c", url::query_unescape).unwrap(), "a+b c");
    assert!(unescape_generic("bad%zz", url::path_unescape).is_err());
}

#[test]
fn a_path_that_cannot_be_unescaped_is_taken_as_it_is() {
    assert_eq!(likely_unescape_generic("%2Fa%2Fb%2F", url::path_unescape), "a/b/");
    assert_eq!(likely_unescape_generic("/bad%zz/", url::path_unescape), "/bad%zz/");
    assert_eq!(likely_unescape_generic("", url::path_unescape), "");
}

#[test]
fn the_objects_of_a_call_are_set_on_its_request_info_and_the_rest_of_the_info_is_kept() {
    let base = Ctx::background();
    let info = logger::ReqInfo { api: "DeleteObjects".to_string(), request_id: "req-1".to_string(), ..Default::default() };
    info.append_tags("tag", "value");
    let ctx = logger::set_req_info(&base, Arc::new(info));
    let objects = [ObjectV { object_name: "a".to_string(), version_id: "v1".to_string() }, ObjectV { object_name: "b".to_string(), version_id: String::new() }];

    let updated = update_req_context(&ctx, &objects);
    let info = logger::request_info(&updated);
    let listed: Vec<(String, String)> = info.objects.iter().map(|object| (object.object_name.clone(), object.version_id.clone())).collect();
    assert_eq!(listed, vec![("a".to_string(), "v1".to_string()), ("b".to_string(), String::new())]);
    assert_eq!((info.api.as_str(), info.request_id.as_str()), ("DeleteObjects", "req-1"));
    assert_eq!(info.get_tags_map(), HashMap::from([("tag".to_string(), "value".to_string())]));
    // The context it came from is left as it was.
    assert!(logger::request_info(&ctx).objects.is_empty());
    // A call with no objects clears the list.
    assert!(logger::request_info(&update_req_context(&updated, &[])).objects.is_empty());
}

#[test]
fn a_context_without_request_info_gets_one_with_the_objects() {
    let updated = update_req_context(&Ctx::background(), &[ObjectV { object_name: "only".to_string(), version_id: "v".to_string() }]);
    let info = logger::request_info(&updated);
    assert_eq!(info.objects.len(), 1);
    assert_eq!(info.objects[0].object_name, "only");
}

fn call_head(target: &str) -> ReqHead {
    let mut headers = HeaderMap::new();
    headers.insert(::http::header::HOST, "s3.example.com:9000".parse().unwrap());
    headers.insert(::http::header::USER_AGENT, "tester/1.0".parse().unwrap());
    ReqHead::new(&Method::GET, &target.parse::<Uri>().unwrap(), &headers, "10.1.2.3:4567", false)
}

#[test]
fn the_context_of_a_call_carries_the_request_info_of_its_head_and_route() {
    let app = AppState::new();
    app.cfg.site.write().region = "eu-west-1".to_string();
    let vars = HashMap::from([("bucket".to_string(), "photos".to_string()), ("object".to_string(), "%2Fdir%2Fmy%20key".to_string())]);
    let ctx = new_context(&app, &Ctx::background(), &call_head("/photos/dir/my%20key?versionId=%20v1%20"), &vars, ("GetObject", "req-7"));
    let info = logger::request_info(&ctx);
    assert_eq!(info.api, "GetObject");
    assert_eq!(info.request_id, "req-7");
    assert_eq!(info.bucket_name.get(), "photos");
    assert_eq!(info.object_name.get(), "dir/my key");
    assert_eq!(info.version_id.get(), "v1");
    assert_eq!(info.remote_host, "10.1.2.3");
    assert_eq!(info.host, "s3.example.com:9000");
    assert_eq!(info.user_agent, "tester/1.0");
    assert_eq!(info.site_region, "eu-west-1");
    assert_eq!(info.deployment_id, app.rt.deployment_id());
}

#[test]
fn a_call_without_route_variables_has_a_request_info_without_a_bucket_and_an_object() {
    let app = AppState::new();
    let ctx = new_context(&app, &Ctx::background(), &call_head("/"), &HashMap::new(), ("ListBuckets", "req-8"));
    let info = logger::request_info(&ctx);
    assert_eq!((info.bucket_name.get().as_str(), info.object_name.get().as_str(), info.version_id.get().as_str()), ("", "", ""));
    assert_eq!(info.api, "ListBuckets");
    // An object name that cannot be unescaped stays as the route gave it.
    let vars = HashMap::from([("bucket".to_string(), "b".to_string()), ("object".to_string(), "bad%zz".to_string())]);
    let ctx = new_context(&app, &Ctx::background(), &call_head("/b/bad%25zz"), &vars, ("GetObject", "req-9"));
    assert_eq!(logger::request_info(&ctx).object_name.get(), "bad%zz");
}

#[test]
fn a_node_of_a_distributed_deployment_names_itself_as_the_host_of_a_call() {
    let app = AppState::new();
    app.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    *app.rt.local_node_name.write() = "node-3:9000".to_string();
    let ctx = new_context(&app, &Ctx::background(), &call_head("/"), &HashMap::new(), ("ListBuckets", "req-10"));
    assert_eq!(logger::request_info(&ctx).host, "node-3:9000");
}

#[test]
fn the_longest_common_prefix_of_names_is_what_they_share_from_the_left() {
    assert_eq!(lcp(&[], true), "");
    assert_eq!(lcp(&names(&["single"]), true), "single");
    assert_eq!(lcp(&names(&["interview", "internet", "interval"]), true), "inter");
    assert_eq!(lcp(&names(&["flight", "flow", "flower"]), true), "fl");
    assert_eq!(lcp(&names(&["same", "same"]), true), "same");
    assert_eq!(lcp(&names(&["abc", "xyz"]), true), "");
    assert_eq!(lcp(&names(&["ab", "abc"]), true), "ab");
    assert_eq!(lcp(&names(&["", "abc"]), true), "", "an empty first name shares nothing");
    assert_eq!(lcp(&names(&["abc", ""]), true), "", "an empty later name shares nothing");
    assert_eq!(lcp(&names(&["abc", "abd", ""]), true), "");
}

#[test]
fn the_longest_common_suffix_of_names_is_what_they_share_from_the_right() {
    assert_eq!(lcp_suffix(&[]), "");
    assert_eq!(lcp_suffix(&names(&["single.example.com"])), "single.example.com");
    assert_eq!(lcp_suffix(&names(&["a.example.com", "b.example.com"])), ".example.com");
    assert_eq!(lcp_suffix(&names(&["xabc", "yabc", "zzabc"])), "abc");
    assert_eq!(lcp_suffix(&names(&["abc", "xyz"])), "");
    assert_eq!(lcp_suffix(&names(&["bc", "abc"])), "bc");
    assert_eq!(lcp_suffix(&names(&["example.com", "my.example.com"])), "example.com");
    assert_eq!(lcp_suffix(&names(&["", "abc"])), "");
    assert_eq!(lcp_suffix(&names(&["abc", ""])), "");
}

#[test]
fn a_multi_byte_character_that_the_names_share_is_kept_whole() {
    // A shared multi-byte tail is returned whole.
    assert_eq!(lcp_suffix(&names(&["a\u{e9}", "b\u{e9}"])), "\u{e9}");
    assert_eq!(lcp(&names(&["\u{e9}a", "\u{e9}b"]), true), "\u{e9}");
}

#[test]
fn the_mode_of_the_server_follows_its_setup_in_a_fixed_order() {
    let app = AppState::new();
    assert_eq!(get_srv_mode(&app.rt), GLOBAL_SRV_MODE_FS);
    app.rt.is_erasure_sd.store(true, Ordering::SeqCst);
    assert_eq!(get_srv_mode(&app.rt), GLOBAL_SRV_MODE_ERASURE_SD);
    app.rt.is_erasure.store(true, Ordering::SeqCst);
    assert_eq!(get_srv_mode(&app.rt), GLOBAL_SRV_MODE_ERASURE);
    app.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    assert_eq!(get_srv_mode(&app.rt), GLOBAL_SRV_MODE_DIST_ERASURE);
}

#[test]
fn a_node_count_of_a_server_without_endpoints_is_one_and_the_service_account_claim_is_named() {
    let app = AppState::new();
    assert_eq!(total_node_count(&app.rt), 1);
    assert_eq!(iam_policy_claim_name_sa(), "sa-policy");
}
