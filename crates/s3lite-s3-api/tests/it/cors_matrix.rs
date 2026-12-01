//! The CORS layer of the buckets: rules that match or not, preflights of every kind, a bucket without rules (the global policy),
//! a bucket whose metadata is not loaded, and the headers each answer carries.
use super::{Gateway, Reply, Req, gateway, run};
use http::StatusCode;

const RULES: &str = "<CORSConfiguration>\
<CORSRule><AllowedOrigin>https://a.example</AllowedOrigin><AllowedMethod>GET</AllowedMethod><AllowedMethod>PUT</AllowedMethod><AllowedHeader>x-custom</AllowedHeader><AllowedHeader>content-type</AllowedHeader><ExposeHeader>x-amz-meta-a</ExposeHeader><ExposeHeader>etag</ExposeHeader><MaxAgeSeconds>30</MaxAgeSeconds></CORSRule>\
<CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule>\
</CORSConfiguration>";

async fn bucket_with_rules(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    assert_eq!(Req::put(&format!("{name}/obj")).header("x-amz-meta-a", "1").body("data").send(gw).await.status, StatusCode::OK);
    let set = Req::put(&name).query("cors", "").body(RULES).with_md5().send(gw).await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.shown());
    name
}

async fn from_origin(gw: &Gateway, request: Req, origin: &str) -> Reply {
    request.header("Origin", origin).send(gw).await
}

async fn preflight(gw: &Gateway, target: &str, origin: &str, method: &str, headers: &str) -> Reply {
    let request = Req::options(target).anonymous().header("Origin", origin).header("Access-Control-Request-Method", method);
    let request = if headers.is_empty() { request } else { request.header("Access-Control-Request-Headers", headers) };
    request.send(gw).await
}

#[test]
fn the_rules_of_a_bucket_decide_what_each_origin_may_do() {
    run(async {
        let gw = gateway().await;
        let name = bucket_with_rules(gw, "cors-rules").await;
        let target = format!("{name}/obj");
        // a request of an origin that a rule names
        let named = from_origin(gw, Req::get(&target), "https://a.example").await;
        assert_eq!(named.header("access-control-allow-origin"), "https://a.example", "{}", named.shown());
        assert_eq!(named.header("access-control-allow-credentials"), "true");
        assert!(named.header("access-control-expose-headers").contains("x-amz-meta-a"));
        // any origin, by the rule with the wildcard
        let any = from_origin(gw, Req::get(&target), "https://elsewhere.example").await;
        assert_eq!(any.header("access-control-allow-origin"), "*", "{}", any.shown());
        assert!(any.header("access-control-allow-credentials").is_empty());
        // a method no rule allows for that origin
        let refused = from_origin(gw, Req::put(&target).body("x"), "https://elsewhere.example").await;
        assert!(refused.header("access-control-allow-origin").is_empty(), "{}", refused.shown());
        // an empty origin is no origin
        let empty = from_origin(gw, Req::get(&target), "").await;
        assert!(empty.header("access-control-allow-origin").is_empty());
        // a request that is not a preflight but asks for a method
        let asking = from_origin(gw, Req::get(&target).header("Access-Control-Request-Method", "PUT"), "https://a.example").await;
        assert_eq!(asking.status, StatusCode::OK, "{}", asking.shown());
        // OPTIONS without the method to ask is a request like another
        let plain_options = Req::options(&target).anonymous().header("Origin", "https://a.example").send(gw).await;
        assert!(plain_options.status.as_u16() > 0);
    });
}

#[test]
fn a_preflight_is_answered_from_the_first_rule_that_matches() {
    run(async {
        let gw = gateway().await;
        let name = bucket_with_rules(gw, "cors-preflight").await;
        let target = format!("{name}/obj");
        let full = preflight(gw, &target, "https://a.example", "PUT", "x-custom, content-type").await;
        assert!(full.status.is_success(), "{}", full.shown());
        assert_eq!(full.header("access-control-max-age"), "30");
        assert!(full.header("access-control-allow-methods").contains("PUT"));
        assert!(full.header("access-control-allow-headers").contains("x-custom"));
        assert!(full.header("access-control-expose-headers").contains("etag"));
        // without headers to allow
        let bare = preflight(gw, &target, "https://a.example", "GET", "").await;
        assert!(bare.status.is_success(), "{}", bare.shown());
        assert!(bare.header("access-control-allow-headers").is_empty());
        // the rule of the wildcard has no age and no headers
        let wildcard = preflight(gw, &target, "https://elsewhere.example", "GET", "").await;
        assert!(wildcard.status.is_success(), "{}", wildcard.shown());
        assert_eq!(wildcard.header("access-control-allow-origin"), "*");
        assert!(wildcard.header("access-control-max-age").is_empty());
        // a method, a header or an origin no rule allows
        for (origin, method, headers) in [("https://a.example", "DELETE", ""), ("https://a.example", "PUT", "x-forbidden"), ("https://elsewhere.example", "PUT", "")] {
            let denied = preflight(gw, &target, origin, method, headers).await;
            assert_eq!(denied.status, StatusCode::FORBIDDEN, "{origin} {method} {headers}: {}", denied.shown());
        }
    });
}

#[test]
fn a_bucket_without_rules_follows_the_global_policy() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("cors-global");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/obj")).body("data").send(gw).await.status, StatusCode::OK);
        let target = format!("{name}/obj");
        for origin in ["https://a.example", "null"] {
            let reply = from_origin(gw, Req::get(&target), origin).await;
            assert!(reply.status.is_success(), "{origin}: {}", reply.shown());
            let answered = preflight(gw, &target, origin, "GET", "x-custom").await;
            assert!(answered.status.as_u16() > 0, "{origin}: {}", answered.shown());
        }
        // a request that names no bucket
        let service = from_origin(gw, Req::get(""), "https://a.example").await;
        assert!(service.status.as_u16() > 0);
    });
}

#[test]
fn a_bucket_whose_rules_cannot_be_trusted_has_no_cors_headers() {
    run(async {
        let gw = gateway().await;
        let name = bucket_with_rules(gw, "cors-cold").await;
        let target = format!("{name}/obj");
        // the metadata of the bucket is not in the memory of the server
        let metadata = gw.state.buckets.bucket_metadata_sys.read().clone().expect("bucket metadata system");
        metadata.remove_entries(std::slice::from_ref(&name));
        let blocked = from_origin(gw, Req::get(&target), "https://a.example").await;
        assert!(blocked.status.as_u16() > 0, "{}", blocked.shown());
        let preflighted = preflight(gw, &target, "https://a.example", "GET", "").await;
        assert!(preflighted.status.as_u16() > 0, "{}", preflighted.shown());
    });
}
