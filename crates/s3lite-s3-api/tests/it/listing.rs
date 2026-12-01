//! ListObjects (v1, v2) and ListObjectVersions: prefixes, delimiters, paging, encoding and the refusals.
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn filled(gw: &Gateway, stem: &str, keys: &[&str]) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    for key in keys {
        let put = Req::put(&format!("{name}/{key}")).body(key.as_bytes().to_vec()).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{key}: {}", put.text());
    }
    name
}

fn count(text: &str, tag: &str) -> usize {
    text.matches(&format!("<{tag}>")).count()
}

#[test]
fn version_two_lists_with_prefix_delimiter_and_paging() {
    run(async {
        let gw = gateway().await;
        let name = filled(gw, "lv2", &["a/1", "a/2", "b/1", "c", "d"]).await;
        let all = Req::get(&name).query("list-type", "2").send(gw).await;
        assert_eq!(all.status, StatusCode::OK, "{}", all.shown());
        assert_eq!(count(&all.text(), "Contents"), 5);
        assert_eq!(all.element("KeyCount").as_deref(), Some("5"));
        let grouped = Req::get(&name).query("list-type", "2").query("delimiter", "/").send(gw).await;
        assert_eq!(count(&grouped.text(), "CommonPrefixes"), 2, "{}", grouped.shown());
        assert_eq!(count(&grouped.text(), "Contents"), 2);
        let prefixed = Req::get(&name).query("list-type", "2").query("prefix", "a/").send(gw).await;
        assert_eq!(count(&prefixed.text(), "Contents"), 2);
        let first = Req::get(&name).query("list-type", "2").query("max-keys", "2").send(gw).await;
        assert_eq!(first.element("IsTruncated").as_deref(), Some("true"), "{}", first.shown());
        let token = first.element("NextContinuationToken").expect("token");
        let second = Req::get(&name).query("list-type", "2").query("max-keys", "2").query("continuation-token", &token).send(gw).await;
        assert_eq!(count(&second.text(), "Contents"), 2, "{}", second.shown());
        assert_eq!(second.element("ContinuationToken").as_deref(), Some(token.as_str()));
        let after = Req::get(&name).query("list-type", "2").query("start-after", "b/1").query("fetch-owner", "true").send(gw).await;
        assert_eq!(count(&after.text(), "Contents"), 2, "{}", after.shown());
        assert!(after.text().contains("<Owner>"), "{}", after.shown());
        let encoded = Req::get(&name).query("list-type", "2").query("encoding-type", "url").query("prefix", "a/").send(gw).await;
        assert_eq!(encoded.element("EncodingType").as_deref(), Some("url"));
        let empty = Req::get(&name).query("list-type", "2").query("max-keys", "0").send(gw).await;
        assert_eq!(count(&empty.text(), "Contents"), 0, "{}", empty.shown());
    });
}

#[test]
fn version_two_refuses_malformed_queries() {
    run(async {
        let gw = gateway().await;
        let name = filled(gw, "lv2bad", &["x"]).await;
        let negative = Req::get(&name).query("list-type", "2").query("max-keys", "-1").send(gw).await;
        assert_eq!(negative.error_code(), "InvalidArgument", "{}", negative.shown());
        let encoding = Req::get(&name).query("list-type", "2").query("encoding-type", "base64").send(gw).await;
        assert!(encoding.status.is_client_error(), "{}", encoding.shown());
        let token = Req::get(&name).query("list-type", "2").query("continuation-token", "!!!").send(gw).await;
        assert_eq!(token.error_code(), "InvalidArgument", "{}", token.shown());
        let blank = Req::get(&name).query("list-type", "2").query("continuation-token", "").send(gw).await;
        assert_eq!(blank.error_code(), "InvalidArgument", "{}", blank.shown());
        let prefix = Req::get(&name).query("list-type", "2").query("prefix", "a/../b").send(gw).await;
        assert!(prefix.status.is_client_error(), "{}", prefix.shown());
        let absent = Req::get("no-such-bucket-list").query("list-type", "2").send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchBucket");
    });
}

#[test]
fn version_one_lists_with_markers() {
    run(async {
        let gw = gateway().await;
        let name = filled(gw, "lv1", &["k1", "k2", "k3", "dir/k4"]).await;
        let all = Req::get(&name).send(gw).await;
        assert_eq!(all.status, StatusCode::OK, "{}", all.shown());
        assert_eq!(count(&all.text(), "Contents"), 4);
        assert!(all.text().contains("<Owner>"));
        let page = Req::get(&name).query("max-keys", "2").send(gw).await;
        assert_eq!(page.element("IsTruncated").as_deref(), Some("true"), "{}", page.shown());
        let marker = page.element("NextMarker").or_else(|| Some("k2".to_string())).unwrap();
        let next = Req::get(&name).query("marker", &marker).send(gw).await;
        assert!(count(&next.text(), "Contents") >= 1, "{}", next.shown());
        let grouped = Req::get(&name).query("delimiter", "/").query("encoding-type", "url").send(gw).await;
        assert_eq!(count(&grouped.text(), "CommonPrefixes"), 1, "{}", grouped.shown());
        let foreign = Req::get(&name).query("prefix", "k").query("marker", "a").send(gw).await;
        assert_eq!(foreign.error_code(), "NotImplemented", "{}", foreign.shown());
        assert_eq!(Req::get(&name).query("max-keys", "-3").send(gw).await.error_code(), "InvalidArgument");
    });
}

#[test]
fn versions_and_delete_markers_are_listed_apart() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("lver");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let on = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
        assert_eq!(on.status, StatusCode::OK);
        let target = format!("{name}/obj");
        Req::put(&target).body("one").send(gw).await;
        Req::put(&target).body("two").send(gw).await;
        Req::put(&format!("{name}/dir/inner")).body("x").send(gw).await;
        Req::delete(&target).send(gw).await;
        let listed = Req::get(&name).query("versions", "").send(gw).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.shown());
        assert_eq!(count(&listed.text(), "Version"), 3, "{}", listed.shown());
        assert_eq!(count(&listed.text(), "DeleteMarker"), 1);
        assert!(listed.text().contains("<IsLatest>true</IsLatest>"));
        let grouped = Req::get(&name).query("versions", "").query("delimiter", "/").send(gw).await;
        assert_eq!(count(&grouped.text(), "CommonPrefixes"), 1, "{}", grouped.shown());
        let page = Req::get(&name).query("versions", "").query("max-keys", "1").send(gw).await;
        assert_eq!(page.element("IsTruncated").as_deref(), Some("true"), "{}", page.shown());
        let key_marker = page.element("NextKeyMarker").expect("marker");
        let next = Req::get(&name).query("versions", "").query("max-keys", "1").query("key-marker", &key_marker);
        let next = match page.element("NextVersionIdMarker") {
            Some(version) => next.query("version-id-marker", &version),
            None => next,
        };
        let next = next.send(gw).await;
        assert_eq!(next.status, StatusCode::OK, "{}", next.shown());
        let encoded = Req::get(&name).query("versions", "").query("encoding-type", "url").send(gw).await;
        assert_eq!(encoded.element("EncodingType").as_deref(), Some("url"));
        assert_eq!(Req::get(&name).query("versions", "").query("max-keys", "-1").send(gw).await.error_code(), "InvalidArgument");
    });
}
