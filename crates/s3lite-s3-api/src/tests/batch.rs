//! The multi-object delete in its less common forms, the restore of an object that was never tiered and the CORS paths of
//! buckets without rules.
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn versioned(gw: &Gateway, stem: &str) -> String {
    let name = bucket(gw, stem).await;
    let on = Req::put(&name).query("versioning", "").body("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>").send(gw).await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.shown());
    name
}

fn delete_document(keys: impl Iterator<Item = String>) -> String {
    let objects: String = keys.map(|key| format!("<Object><Key>{key}</Key></Object>")).collect();
    format!("<Delete>{objects}</Delete>")
}

#[test]
fn a_multi_delete_needs_between_one_and_a_thousand_objects_and_a_checksum() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "batchlimits").await;
        let empty = Req::post(&name).query("delete", "").body("<Delete></Delete>").with_md5().send(gw).await;
        assert_eq!(empty.error_code(), "MalformedXML", "{}", empty.shown());
        let many = Req::post(&name).query("delete", "").body(delete_document((0..1001).map(|number| format!("k{number}")))).with_md5().send(gw).await;
        assert_eq!(many.error_code(), "MalformedXML", "{}", many.shown());
        let unchecked = Req::post(&name).query("delete", "").body(delete_document(std::iter::once("a".to_string()))).send(gw).await;
        assert_eq!(unchecked.status, StatusCode::BAD_REQUEST, "{}", unchecked.shown());
    });
}

#[test]
fn a_multi_delete_in_a_versioned_bucket_leaves_markers_and_removes_versions_and_folders() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "batchmarkers").await;
        let put = Req::put(&format!("{name}/kept")).body("v1").send(gw).await;
        let version = put.header("x-amz-version-id").to_string();
        assert_eq!(Req::put(&format!("{name}/folder/")).body("").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&format!("{name}/folder/inner")).body("in").send(gw).await.status, StatusCode::OK);
        let marked = Req::post(&name).query("delete", "").body("<Delete><Object><Key>kept</Key></Object><Object><Key>/slash</Key></Object><Object><Key>folder/</Key></Object></Delete>").with_md5().send(gw).await;
        assert_eq!(marked.status, StatusCode::OK, "{}", marked.shown());
        assert!(marked.text().contains("<DeleteMarker>true</DeleteMarker>"), "{}", marked.shown());
        assert!(marked.text().contains("<DeleteMarkerVersionId>"), "{}", marked.shown());
        let marker = marked.element("DeleteMarkerVersionId").unwrap();
        let removed = Req::post(&name)
            .query("delete", "")
            .body(format!("<Delete><Object><Key>kept</Key><VersionId>{version}</VersionId></Object><Object><Key>kept</Key><VersionId>{marker}</VersionId></Object></Delete>"))
            .with_md5()
            .send(gw)
            .await;
        assert_eq!(removed.status, StatusCode::OK, "{}", removed.shown());
        assert_eq!(removed.text().matches("<Deleted>").count(), 2, "{}", removed.shown());
        let gone = Req::get(&format!("{name}/kept")).send(gw).await;
        assert_eq!(gone.status, StatusCode::NOT_FOUND, "{}", gone.shown());
    });
}

#[test]
fn restoring_an_object_that_is_not_in_a_tier_is_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "restorerefused").await;
        let target = format!("{name}/obj");
        assert_eq!(Req::put(&target).body("local").send(gw).await.status, StatusCode::OK);
        let empty = Req::post(&target).query("restore", "").send(gw).await;
        assert!(empty.status.is_client_error(), "{}", empty.shown());
        let request = "<RestoreRequest><Days>1</Days></RestoreRequest>";
        let local = Req::post(&target).query("restore", "").body(request).send(gw).await;
        assert!(local.status.is_client_error(), "{}", local.shown());
        let absent = Req::post(&format!("{name}/absent")).query("restore", "").body(request).send(gw).await;
        assert_eq!(absent.error_code(), "NoSuchKey", "{}", absent.shown());
        let malformed = Req::post(&target).query("restore", "").body("<RestoreRequest><Days>-3</Days></RestoreRequest>").send(gw).await;
        assert!(malformed.status.is_client_error(), "{}", malformed.shown());
    });
}

#[test]
fn a_bucket_without_rules_follows_the_global_cors_policy() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "corsglobal").await;
        let plain = Req::get(&name).header("Origin", "https://site.example.com").send(gw).await;
        assert_eq!(plain.status, StatusCode::OK, "{}", plain.shown());
        let null_origin = Req::get(&name).header("Origin", "null").send(gw).await;
        assert_eq!(null_origin.status, StatusCode::OK, "{}", null_origin.shown());
        let preflight = Req::options(&name).anonymous().header("Origin", "https://site.example.com").header("Access-Control-Request-Method", "GET").send(gw).await;
        assert_eq!(preflight.status, StatusCode::OK, "{}", preflight.shown());
        let empty_origin = Req::get(&name).header("Origin", "").send(gw).await;
        assert_eq!(empty_origin.status, StatusCode::OK, "{}", empty_origin.shown());
        let service = Req::get("").header("Origin", "https://site.example.com").send(gw).await;
        assert_eq!(service.status, StatusCode::OK, "{}", service.shown());
    });
}

#[test]
fn rules_with_a_wildcard_origin_answer_any_site_and_vary_by_origin() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "corswild").await;
        let rules = "<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>GET</AllowedMethod><AllowedHeader>*</AllowedHeader></CORSRule></CORSConfiguration>";
        assert_eq!(Req::put(&name).query("cors", "").body(rules).with_md5().send(gw).await.status, StatusCode::OK);
        let reply = Req::get(&name).header("Origin", "https://any.example.com").send(gw).await;
        assert_eq!(reply.header("access-control-allow-origin"), "*", "{}", reply.shown());
        assert!(reply.header("vary").eq_ignore_ascii_case("origin"), "{}", reply.shown());
        let preflight = Req::options(&name)
            .anonymous()
            .header("Origin", "https://any.example.com")
            .header("Access-Control-Request-Method", "GET")
            .header("Access-Control-Request-Headers", "x-anything, x-else")
            .send(gw)
            .await;
        assert_eq!(preflight.status, StatusCode::OK, "{}", preflight.shown());
        assert_eq!(preflight.header("access-control-allow-origin"), "*");
        assert!(preflight.header("access-control-allow-headers").contains("x-anything"), "{}", preflight.shown());
        let wrong_method = Req::options(&name).anonymous().header("Origin", "https://any.example.com").header("Access-Control-Request-Method", "DELETE").send(gw).await;
        assert_eq!(wrong_method.status, StatusCode::FORBIDDEN, "{}", wrong_method.shown());
        let head = Req::head(&name).header("Origin", "https://any.example.com").send(gw).await;
        assert_eq!(head.header("access-control-allow-origin"), "", "HEAD is not an allowed method of the rule");
        assert_eq!(Req::delete(&name).query("cors", "").send(gw).await.status, StatusCode::NO_CONTENT);
    });
}
