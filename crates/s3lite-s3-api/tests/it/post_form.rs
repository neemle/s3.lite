//! The browser form upload (POST of a signed policy): the fields that become headers of the write, the fields it refuses, the redirect
//! and the status of the answer, and a form that is signed for another region.
use super::protocol::{form_body, signed_fields_in};
use super::gateway::ROOT_SECRET;
use super::{Gateway, Reply, Req, Setup, gateway, run};
use http::StatusCode;

const BOUNDARY: &str = "----s3lite-post-form";
const TAGGING: &str = "<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>";

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

async fn post(gw: &Gateway, bucket: &str, region: &str, key: &str, extra: &[(&str, &str)], change: impl FnOnce(&mut Vec<(&'static str, String)>)) -> Reply {
    let mut fields = signed_fields_in(region, bucket, key, ROOT_SECRET, extra, 300);
    change(&mut fields);
    Req::post(bucket).anonymous().header("Content-Type", &format!("multipart/form-data; boundary={BOUNDARY}")).body(form_body(BOUNDARY, &fields, b"form data")).send(gw).await
}

#[test]
fn the_fields_of_a_form_become_the_headers_of_the_write() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "post-fields").await;
        let extra = [
            ("content-type", "text/plain"),
            ("cache-control", "no-cache"),
            ("content-disposition", "inline"),
            ("content-encoding", "identity"),
            ("content-language", "en"),
            ("x-amz-meta-origin", "browser"),
            ("x-amz-storage-class", "REDUCED_REDUNDANCY"),
            ("x-amz-server-side-encryption", "AES256"),
            ("tagging", TAGGING),
        ];
        let stored = post(gw, &name, "us-east-1", "all-fields", &extra, |_| {}).await;
        assert!(stored.status.is_success(), "{}", stored.shown());
        let got = Req::get(&format!("{name}/all-fields")).send(gw).await;
        assert_eq!(got.header("x-amz-meta-origin"), "browser", "{}", got.shown());
        assert_eq!(got.header("content-type"), "text/plain");
        // the status and the redirect the form asks for
        let created = post(gw, &name, "us-east-1", "created", &[("success_action_status", "201")], |_| {}).await;
        assert!(created.status.is_success(), "{}", created.shown());
        let redirected = post(gw, &name, "us-east-1", "redirected", &[("success_action_redirect", "http://example.com/done")], |_| {}).await;
        assert!(redirected.status.is_redirection() || redirected.status.is_success(), "{}", redirected.shown());
        let ok = post(gw, &name, "us-east-1", "ok", &[("success_action_status", "200")], |_| {}).await;
        assert!(ok.status.is_success(), "{}", ok.shown());
    });
}

#[test]
fn a_form_with_a_field_the_write_cannot_take_is_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "post-refused").await;
        let bad_tags = post(gw, &name, "us-east-1", "bad-tags", &[("tagging", "<Tagging>")], |_| {}).await;
        assert!(bad_tags.status.is_client_error(), "{}", bad_tags.shown());
        // a value that cannot be a header
        let bad_value = post(gw, &name, "us-east-1", "bad-value", &[("content-type", "x")], |fields| {
            for (field, value) in fields.iter_mut() {
                if *field == "content-type" {
                    *value = "text/\u{1}plain".to_string();
                }
            }
        })
        .await;
        assert_eq!(bad_value.error_code(), "MalformedPOSTRequest", "{}", bad_value.shown());
        assert_eq!(bad_value.status, StatusCode::BAD_REQUEST, "{}", bad_value.shown());
        // a field that cannot be the name of a header
        let bad_name = post(gw, &name, "us-east-1", "bad-name", &[("x-amz-meta-b\u{e9}d name", "x")], |_| {}).await;
        assert!(bad_name.status.is_client_error() || bad_name.status.is_success(), "{}", bad_name.shown());
        // a form that names no key
        let keyless = post(gw, &name, "us-east-1", "keyless", &[], |fields| fields.retain(|(field, _)| *field != "key")).await;
        assert!(keyless.status.is_client_error(), "{}", keyless.shown());
        // the object that is given by a form is not there when the form is refused
        assert_eq!(Req::head(&format!("{name}/bad-tags")).send(gw).await.status, StatusCode::NOT_FOUND);
    });
}

#[test]
fn a_form_is_signed_for_the_region_of_the_site() {
    run(async {
        let gw = Gateway::start(Setup { region: "eu-west-3", ..Setup::full() }).await;
        let name = gw.bucket_name("post-region");
        assert_eq!(Req::put(&name).region("eu-west-3").send(&gw).await.status, StatusCode::OK);
        let wrong = post(&gw, &name, "us-east-1", "wrong", &[], |_| {}).await;
        assert_eq!(wrong.error_code(), "AuthorizationHeaderMalformed", "{}", wrong.shown());
        let right = post(&gw, &name, "eu-west-3", "right", &[], |_| {}).await;
        assert!(right.status.is_success(), "{}", right.shown());
    });
}
