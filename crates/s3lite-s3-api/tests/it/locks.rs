//! Object lock on the write path: the headers of a PUT, the default retention of the bucket, what a read shows of it and
//! what a delete may do to a protected version.
use super::{gateway, run, Gateway, Req};
use http::StatusCode;

async fn locked_bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    let created = Req::put(&name).header("x-amz-bucket-object-lock-enabled", "true").send(gw).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
    name
}

#[test]
fn a_put_with_lock_headers_is_protected_and_shows_its_lock() {
    run(async {
        let gw = gateway().await;
        let name = locked_bucket(gw, "lockput").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target)
            .header("x-amz-object-lock-mode", "GOVERNANCE")
            .header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z")
            .header("x-amz-object-lock-legal-hold", "ON")
            .body("protected")
            .send(gw)
            .await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let version = put.header("x-amz-version-id").to_string();
        let head = Req::head(&target).send(gw).await;
        assert_eq!(head.header("x-amz-object-lock-mode"), "GOVERNANCE");
        assert_eq!(head.header("x-amz-object-lock-legal-hold"), "ON");
        assert!(head.header("x-amz-object-lock-retain-until-date").starts_with("2037-01-01"), "{}", head.header("x-amz-object-lock-retain-until-date"));
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.header("x-amz-object-lock-mode"), "GOVERNANCE");
        let denied = Req::delete(&target).query("versionId", &version).send(gw).await;
        assert_eq!(denied.status, StatusCode::BAD_REQUEST, "{}", denied.shown());
        let marker = Req::delete(&target).send(gw).await;
        assert_eq!(marker.status, StatusCode::NO_CONTENT, "a delete without a version only adds a marker: {}", marker.shown());
        let multi = Req::post(&name)
            .query("delete", "")
            .body(format!("<Delete><Object><Key>obj</Key><VersionId>{version}</VersionId></Object></Delete>"))
            .with_md5()
            .send(gw)
            .await;
        assert!(multi.text().contains("<Error>"), "the batch delete refuses the protected version: {}", multi.shown());
        let bypass = Req::post(&name)
            .query("delete", "")
            .header("x-amz-bypass-governance-retention", "true")
            .body(format!("<Delete><Object><Key>obj</Key><VersionId>{version}</VersionId></Object></Delete>"))
            .with_md5()
            .send(gw)
            .await;
        assert!(bypass.text().contains("<Error>"), "a legal hold stays even with the bypass: {}", bypass.shown());
    });
}

#[test]
fn the_default_retention_of_the_bucket_protects_what_arrives_without_headers() {
    run(async {
        let gw = gateway().await;
        let name = locked_bucket(gw, "lockdefault").await;
        let document = "<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>";
        assert_eq!(Req::put(&name).query("object-lock", "").body(document).send(gw).await.status, StatusCode::OK);
        let target = format!("{name}/obj");
        let put = Req::put(&target).body("by default").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let head = Req::head(&target).send(gw).await;
        assert_eq!(head.header("x-amz-object-lock-mode"), "COMPLIANCE");
        let version = put.header("x-amz-version-id").to_string();
        let bypass = Req::delete(&target).query("versionId", &version).header("x-amz-bypass-governance-retention", "true").send(gw).await;
        assert_eq!(bypass.status, StatusCode::BAD_REQUEST, "compliance cannot be bypassed: {}", bypass.shown());
    });
}

#[test]
fn lock_headers_are_refused_where_they_make_no_sense() {
    run(async {
        let gw = gateway().await;
        let plain = gw.bucket_name("locknone");
        assert_eq!(Req::put(&plain).send(gw).await.status, StatusCode::OK);
        let on_plain = Req::put(&format!("{plain}/o")).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").body("x").send(gw).await;
        assert_eq!(on_plain.status, StatusCode::BAD_REQUEST, "{}", on_plain.shown());
        let name = locked_bucket(gw, "lockbad").await;
        let target = format!("{name}/o");
        let no_date = Req::put(&target).header("x-amz-object-lock-mode", "GOVERNANCE").body("x").send(gw).await;
        assert_eq!(no_date.status, StatusCode::BAD_REQUEST, "{}", no_date.shown());
        let past = Req::put(&target).header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2001-01-01T00:00:00.000Z").body("x").send(gw).await;
        assert_eq!(past.status, StatusCode::BAD_REQUEST, "{}", past.shown());
        let bad_mode = Req::put(&target).header("x-amz-object-lock-mode", "FOREVER").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").body("x").send(gw).await;
        assert_eq!(bad_mode.status, StatusCode::BAD_REQUEST, "{}", bad_mode.shown());
        let bad_hold = Req::put(&target).header("x-amz-object-lock-legal-hold", "MAYBE").body("x").send(gw).await;
        assert_eq!(bad_hold.status, StatusCode::BAD_REQUEST, "{}", bad_hold.shown());
        let upload = Req::post(&target).query("uploads", "").header("x-amz-object-lock-mode", "GOVERNANCE").header("x-amz-object-lock-retain-until-date", "2037-01-01T00:00:00.000Z").send(gw).await;
        assert_eq!(upload.status, StatusCode::OK, "{}", upload.shown());
    });
}
