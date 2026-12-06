//! The ways a client talks to the server: presigned URLs, signature V2, aws-chunked bodies with and without trailers,
//! virtual-host addressing, CORS and the browser form upload.
use super::request::Signing;
use super::{gateway, run, Gateway, Req, Setup};
use base64::Engine as _;
use http::StatusCode;
use super::signer::{sum_hmac, SigningScope};
use s3lite_time::Timestamp;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

#[test]
fn a_presigned_url_reads_and_writes_without_an_authorization_header() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "presign").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).signing(Signing::Presigned { expires: 300 }).body("presigned body").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&target).signing(Signing::Presigned { expires: 300 }).send(gw).await;
        assert_eq!(got.body.as_ref(), b"presigned body", "{}", got.shown());
        let expired = Req::get(&target).signing(Signing::Presigned { expires: 60 }).skewed(-3600).send(gw).await;
        assert_eq!(expired.status, StatusCode::FORBIDDEN, "{}", expired.shown());
        let anonymous = Req::get(&target).signing(Signing::Presigned { expires: 300 }).anonymous().send(gw).await;
        assert_eq!(anonymous.status, StatusCode::FORBIDDEN, "{}", anonymous.shown());
        let forged = Req::get(&target).signing(Signing::Presigned { expires: 300 }).user(super::gateway::ROOT_ACCESS, "forged-secret-key").send(gw).await;
        assert_eq!(forged.error_code(), "SignatureDoesNotMatch", "{}", forged.shown());
    });
}

#[test]
fn signature_version_two_is_accepted_in_the_header_and_in_the_query() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "sigv2").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).signing(Signing::V2).body("v2 body").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&target).signing(Signing::V2).send(gw).await;
        assert_eq!(got.body.as_ref(), b"v2 body", "{}", got.shown());
        let presigned = Req::get(&target).signing(Signing::V2Presigned { expires: 300 }).send(gw).await;
        assert_eq!(presigned.body.as_ref(), b"v2 body", "{}", presigned.shown());
        let wrong = Req::get(&target).signing(Signing::V2).user(super::gateway::ROOT_ACCESS, "forged-secret-key").send(gw).await;
        assert_eq!(wrong.error_code(), "SignatureDoesNotMatch", "{}", wrong.shown());
        let expired = Req::get(&target).signing(Signing::V2Presigned { expires: 60 }).skewed(-3600).send(gw).await;
        assert!(expired.status.is_client_error(), "{}", expired.shown());
    });
}

#[test]
fn a_streaming_upload_is_verified_chunk_by_chunk() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "chunked").await;
        let target = format!("{name}/obj");
        let data: Vec<u8> = (0..200_000u32).map(|n| (n % 253) as u8).collect();
        let put = Req::put(&target).signing(Signing::Streaming { chunk: 65536, tamper: false }).body(data.clone()).send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), data.as_slice());
        let empty = Req::put(&format!("{name}/empty")).signing(Signing::Streaming { chunk: 65536, tamper: false }).send(gw).await;
        assert_eq!(empty.status, StatusCode::OK, "{}", empty.shown());
        let tampered = Req::put(&format!("{name}/tampered")).signing(Signing::Streaming { chunk: 65536, tamper: true }).body("a".repeat(70_000)).send(gw).await;
        assert!(!tampered.status.is_success(), "{}", tampered.shown());
        assert_eq!(Req::head(&format!("{name}/tampered")).send(gw).await.status, StatusCode::NOT_FOUND);
    });
}

#[test]
fn an_unsigned_trailing_checksum_is_verified_after_the_body() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "trailer").await;
        let target = format!("{name}/obj");
        let right = vec![("x-amz-checksum-crc32".to_string(), "DUoRhQ==".to_string())];
        let put = Req::put(&target).signing(Signing::UnsignedTrailer { trailer: right }).body("hello world").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(Req::get(&target).send(gw).await.body.as_ref(), b"hello world");
        let wrong = vec![("x-amz-checksum-crc32".to_string(), "AAAAAA==".to_string())];
        let refused = Req::put(&format!("{name}/wrong")).signing(Signing::UnsignedTrailer { trailer: wrong }).body("hello world").send(gw).await;
        assert!(refused.status.is_client_error(), "{}", refused.shown());
    });
}

#[test]
fn virtual_host_addressing_names_the_bucket_in_the_host() {
    run(async {
        let site = Gateway::start(Setup { domains: &["s3.example.com"], ..Setup::bare() }).await;
        let name = site.bucket_name("vhost");
        let created = Req::put("").host(&format!("{name}.s3.example.com")).send(&site).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
        let put = Req::put("hello.txt").host(&format!("{name}.s3.example.com")).body("virtual").send(&site).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let by_path = Req::get(&format!("{name}/hello.txt")).send(&site).await;
        assert_eq!(by_path.body.as_ref(), b"virtual", "{}", by_path.shown());
        let by_host = Req::get("hello.txt").host(&format!("{name}.s3.example.com")).send(&site).await;
        assert_eq!(by_host.body.as_ref(), b"virtual", "{}", by_host.shown());
        let listed = Req::get("").host("s3.example.com").send(&site).await;
        assert_eq!(listed.status, StatusCode::OK, "{}", listed.shown());
    });
}

#[test]
fn bucket_cors_rules_answer_preflights_and_mark_the_answers() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "corsrules").await;
        let rules = "<CORSConfiguration><CORSRule><AllowedOrigin>https://a.example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod><AllowedMethod>PUT</AllowedMethod>\
                     <AllowedHeader>x-custom</AllowedHeader><ExposeHeader>etag</ExposeHeader><MaxAgeSeconds>120</MaxAgeSeconds></CORSRule></CORSConfiguration>";
        assert_eq!(Req::put(&name).query("cors", "").body(rules).with_md5().send(gw).await.status, StatusCode::OK);
        let allowed = Req::options(&name)
            .anonymous()
            .header("Origin", "https://a.example.com")
            .header("Access-Control-Request-Method", "PUT")
            .header("Access-Control-Request-Headers", "x-custom")
            .send(gw)
            .await;
        assert_eq!(allowed.status, StatusCode::OK, "{}", allowed.shown());
        assert_eq!(allowed.header("access-control-allow-origin"), "https://a.example.com");
        assert_eq!(allowed.header("access-control-max-age"), "120");
        assert!(allowed.header("access-control-allow-headers").contains("x-custom"));
        let foreign = Req::options(&name).anonymous().header("Origin", "https://evil.example.org").header("Access-Control-Request-Method", "PUT").send(gw).await;
        assert_eq!(foreign.status, StatusCode::FORBIDDEN, "{}", foreign.shown());
        let head = Req::get(&name).header("Origin", "https://a.example.com").send(gw).await;
        assert_eq!(head.header("access-control-allow-origin"), "https://a.example.com");
        assert_eq!(head.header("access-control-expose-headers"), "etag");
        let other = Req::get(&name).header("Origin", "https://evil.example.org").send(gw).await;
        assert_eq!(other.header("access-control-allow-origin"), "");
        assert_eq!(Req::delete(&name).query("cors", "").send(gw).await.status, StatusCode::NO_CONTENT);
    });
}

pub(super) fn form_body(boundary: &str, fields: &[(&str, String)], file: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").into_bytes());
    }
    body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"upload.bin\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes());
    body.extend_from_slice(file);
    body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
    body
}

/// The fields of a signed POST policy form for `bucket`/`key`; `condition` is one more condition of the policy.
fn signed_fields(bucket: &str, key: &str, secret: &str, extra: &[(&str, &str)], expires_in: i64) -> Vec<(&'static str, String)> {
    signed_fields_in("us-east-1", bucket, key, secret, extra, expires_in)
}

/// The same for a form that is signed for a region.
pub(super) fn signed_fields_in(region: &str, bucket: &str, key: &str, secret: &str, extra: &[(&str, &str)], expires_in: i64) -> Vec<(&'static str, String)> {
    let now = Timestamp::now();
    let date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let scope = SigningScope::new(region, &now, "s3");
    let credential = format!("{}/{}", super::gateway::ROOT_ACCESS, scope.scope());
    let expiration = Timestamp::from_unix(now.unix() + expires_in, 0).expect("a valid time").format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
    let mut conditions = vec![
        format!("{{\"bucket\":\"{bucket}\"}}"),
        format!("[\"eq\",\"$key\",\"{key}\"]"),
        "{\"x-amz-algorithm\":\"AWS4-HMAC-SHA256\"}".to_string(),
        format!("{{\"x-amz-credential\":\"{credential}\"}}"),
        format!("{{\"x-amz-date\":\"{date}\"}}"),
    ];
    conditions.extend(extra.iter().map(|(name, value)| format!("{{\"{name}\":\"{value}\"}}")));
    let policy = format!("{{\"expiration\":\"{expiration}\",\"conditions\":[{}]}}", conditions.join(","));
    let encoded = base64::engine::general_purpose::STANDARD.encode(policy);
    let signature = hex::encode(sum_hmac(&scope.signing_key(secret), encoded.as_bytes()));
    let mut fields = vec![
        ("key", key.to_string()),
        ("x-amz-algorithm", "AWS4-HMAC-SHA256".to_string()),
        ("x-amz-credential", credential),
        ("x-amz-date", date),
        ("policy", encoded),
        ("x-amz-signature", signature),
    ];
    fields.extend(extra.iter().map(|(name, value)| (leak(name), value.to_string())));
    fields
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}

#[test]
fn a_browser_form_uploads_an_object_under_a_signed_policy() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "postform").await;
        let boundary = "----s3lite-boundary";
        let fields = signed_fields(&name, "uploaded/file.bin", super::gateway::ROOT_SECRET, &[("x-amz-meta-origin", "browser")], 300);
        let reply = Req::post(&name)
            .anonymous()
            .header("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
            .body(form_body(boundary, &fields, b"form data"))
            .send(gw)
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.shown());
        assert!(reply.header("location").ends_with("/uploaded/file.bin"), "{}", reply.header("location"));
        let got = Req::get(&format!("{name}/uploaded/file.bin")).send(gw).await;
        assert_eq!(got.body.as_ref(), b"form data");
        assert_eq!(got.header("x-amz-meta-origin"), "browser");

        let expired = signed_fields(&name, "late", super::gateway::ROOT_SECRET, &[], -60);
        let late = Req::post(&name).anonymous().header("Content-Type", &format!("multipart/form-data; boundary={boundary}")).body(form_body(boundary, &expired, b"x")).send(gw).await;
        assert!(late.status.is_client_error(), "{}", late.shown());
        let forged = signed_fields(&name, "forged", "forged-secret-key", &[], 300);
        let refused = Req::post(&name).anonymous().header("Content-Type", &format!("multipart/form-data; boundary={boundary}")).body(form_body(boundary, &forged, b"x")).send(gw).await;
        assert_eq!(refused.error_code(), "SignatureDoesNotMatch", "{}", refused.shown());
        let fanout = [("x-s3lite-fanout-list", "[]".to_string())];
        let mut fields = signed_fields(&name, "fan", super::gateway::ROOT_SECRET, &[], 300);
        fields.extend(fanout);
        let unsupported = Req::post(&name).anonymous().header("Content-Type", &format!("multipart/form-data; boundary={boundary}")).body(form_body(boundary, &fields, b"x")).send(gw).await;
        assert!(unsupported.status.is_client_error(), "{}", unsupported.shown());
    });
}
