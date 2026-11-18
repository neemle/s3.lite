//! The request checks in front of s3s: sizes, host, path components and the authentication types a request may mix.
use super::{gateway, run, Req};
use http::StatusCode;

#[test]
fn oversized_headers_and_metadata_are_refused() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("guard");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let target = format!("{name}/obj");
        let metadata = Req::put(&target).header("x-amz-meta-big", &"m".repeat(3000)).body("x").send(gw).await;
        assert_eq!(metadata.error_code(), "MetadataTooLarge", "{}", metadata.shown());
        let headers = Req::put(&target).header("x-custom", &"h".repeat(9000)).body("x").send(gw).await;
        assert_eq!(headers.error_code(), "MetadataTooLarge", "{}", headers.shown());
        let fine = Req::put(&target).header("x-amz-meta-small", &"m".repeat(1000)).body("x").send(gw).await;
        assert_eq!(fine.status, StatusCode::OK, "{}", fine.shown());
    });
}

#[test]
fn a_host_that_does_not_parse_is_refused() {
    run(async {
        let gw = gateway().await;
        let reply = Req::get("").host("bad host name").send(gw).await;
        assert_eq!(reply.error_code(), "InvalidRequest", "{}", reply.shown());
    });
}

#[test]
fn dot_components_are_refused_in_the_query_except_in_a_delimiter() {
    run(async {
        let gw = gateway().await;
        let name = gw.bucket_name("guarddots");
        assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
        let refused = Req::get(&name).query("prefix", "a/../b").send(gw).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.shown());
        let delimiter = Req::get(&name).query("delimiter", "..").send(gw).await;
        assert_eq!(delimiter.status, StatusCode::OK, "{}", delimiter.shown());
    });
}

#[test]
fn only_one_kind_of_authentication_may_be_used() {
    run(async {
        let gw = gateway().await;
        for (header, value) in [
            ("Authorization", "Bearer token"),
            ("Authorization", "AWS key:signature"),
            ("Authorization", "AWS4-HMAC-SHA256 Credential=key/20260101/us-east-1/s3/aws4_request"),
        ] {
            let both = Req::get("").anonymous().query("AWSAccessKeyId", "key").query("Signature", "x").header(header, value).send(gw).await;
            assert_eq!(both.status, StatusCode::BAD_REQUEST, "{header}: {value}: {}", both.shown());
        }
        let form_and_header = Req::post("some-bucket").anonymous().header("Content-Type", "multipart/form-data; boundary=x").header("Authorization", "AWS4-HMAC-SHA256 Credential=key").send(gw).await;
        assert_eq!(form_and_header.status, StatusCode::BAD_REQUEST, "{}", form_and_header.shown());
    });
}
