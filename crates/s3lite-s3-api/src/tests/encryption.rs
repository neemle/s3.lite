//! Server-side encryption: SSE-S3, SSE-KMS and SSE-C on put, get, head, copy and multipart, the bucket default and the refusals.
use super::{gateway, run, Gateway, Req, Setup};
use base64::Engine as _;
use http::StatusCode;
use md5::Digest as _;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

/// The three SSE-C headers of a customer key made of `byte` repeated.
fn customer(byte: u8) -> [(&'static str, String); 3] {
    let key = [byte; 32];
    [
        ("x-amz-server-side-encryption-customer-algorithm", "AES256".to_string()),
        ("x-amz-server-side-encryption-customer-key", base64::engine::general_purpose::STANDARD.encode(key)),
        ("x-amz-server-side-encryption-customer-key-md5", base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(key))),
    ]
}

fn with(mut request: Req, headers: &[(&str, String)]) -> Req {
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request
}

#[test]
fn sse_s3_encrypts_at_rest_and_reads_back_in_the_clear() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "sses3").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).header("x-amz-server-side-encryption", "AES256").body("secret text").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("x-amz-server-side-encryption"), "AES256");
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.as_ref(), b"secret text", "{}", got.shown());
        assert_eq!(got.header("x-amz-server-side-encryption"), "AES256");
        let head = Req::head(&target).send(gw).await;
        assert_eq!(head.header("x-amz-server-side-encryption"), "AES256");
        assert_eq!(head.header("content-length"), "11");
        let range = Req::get(&target).header("Range", "bytes=7-10").send(gw).await;
        assert_eq!(range.body.as_ref(), b"text");
        let listed = Req::get(&name).query("list-type", "2").send(gw).await;
        assert!(listed.text().contains("<Size>11</Size>"), "{}", listed.shown());
        let request = Req::get(&target).header("x-amz-server-side-encryption", "AES256").send(gw).await;
        assert_eq!(request.status, StatusCode::BAD_REQUEST, "SSE headers on a read are refused: {}", request.text());
        let attributes = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag,ObjectSize").send(gw).await;
        assert_eq!(attributes.element("ObjectSize").as_deref(), Some("11"), "{}", attributes.shown());
    });
}

#[test]
fn sse_kms_names_its_key_and_an_unknown_key_is_refused() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ssekms").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target)
            .header("x-amz-server-side-encryption", "aws:kms")
            .header("x-amz-server-side-encryption-aws-kms-key-id", "gateway-key")
            .body("kms text")
            .send(gw)
            .await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("x-amz-server-side-encryption"), "aws:kms");
        assert_eq!(put.header("x-amz-server-side-encryption-aws-kms-key-id"), "arn:aws:kms:gateway-key");
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.as_ref(), b"kms text", "{}", got.shown());
        assert_eq!(got.header("x-amz-server-side-encryption"), "aws:kms");
        let unknown = Req::put(&format!("{name}/other")).header("x-amz-server-side-encryption", "aws:kms").header("x-amz-server-side-encryption-aws-kms-key-id", "no-such-key").body("x").send(gw).await;
        assert!(unknown.status.is_client_error(), "{}", unknown.shown());
        let context = Req::put(&format!("{name}/ctx"))
            .header("x-amz-server-side-encryption", "aws:kms")
            .header("x-amz-server-side-encryption-context", &base64::engine::general_purpose::STANDARD.encode("{\"purpose\":\"test\"}"))
            .body("with context")
            .send(gw)
            .await;
        assert_eq!(context.status, StatusCode::OK, "{}", context.shown());
        assert!(!Req::head(&format!("{name}/ctx")).send(gw).await.header("x-amz-server-side-encryption-context").is_empty());
    });
}

#[test]
fn sse_c_needs_the_customer_key_on_every_read() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ssec").await;
        let target = format!("{name}/obj");
        let put = with(Req::put(&target), &customer(1)).body("customer text").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        assert_eq!(put.header("x-amz-server-side-encryption-customer-algorithm"), "AES256");
        let got = with(Req::get(&target), &customer(1)).send(gw).await;
        assert_eq!(got.body.as_ref(), b"customer text", "{}", got.shown());
        let head = with(Req::head(&target), &customer(1)).send(gw).await;
        assert_eq!(head.status, StatusCode::OK);
        assert_eq!(head.header("content-length"), "13");
        let wrong = with(Req::get(&target), &customer(2)).send(gw).await;
        assert_eq!(wrong.error_code(), "AccessDenied", "{}", wrong.shown());
        let none = Req::get(&target).send(gw).await;
        assert_eq!(none.status, StatusCode::BAD_REQUEST, "{}", none.shown());
        let head_none = Req::head(&target).send(gw).await;
        assert_eq!(head_none.status, StatusCode::BAD_REQUEST);
        let bad_md5 = with(Req::put(&format!("{name}/bad")), &customer(1)).header("x-amz-server-side-encryption-customer-key-md5", "AAAAAAAAAAAAAAAAAAAAAA==").body("x").send(gw).await;
        assert!(bad_md5.status.is_client_error(), "{}", bad_md5.shown());
        let both = with(Req::put(&format!("{name}/both")), &customer(1)).header("x-amz-server-side-encryption", "AES256").body("x").send(gw).await;
        assert!(both.status.is_client_error(), "{}", both.shown());
        let listed = Req::get(&name).send(gw).await;
        assert_eq!(listed.status, StatusCode::OK);
        let attributes = with(Req::get(&target).query("attributes", ""), &customer(1)).header("x-amz-object-attributes", "ObjectSize").send(gw).await;
        assert_eq!(attributes.element("ObjectSize").as_deref(), Some("13"), "{}", attributes.shown());
        let attributes_none = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ObjectSize").send(gw).await;
        assert_eq!(attributes_none.status, StatusCode::BAD_REQUEST, "{}", attributes_none.shown());
    });
}

#[test]
fn sse_c_needs_a_secure_transport() {
    run(async {
        let plain = Gateway::start(Setup::bare()).await;
        let name = bucket(&plain, "ssecplain").await;
        let refused = with(Req::put(&format!("{name}/obj")), &customer(1)).body("x").send(&plain).await;
        assert_eq!(refused.error_code(), "InvalidRequest", "{}", refused.shown());
    });
}

#[test]
fn the_bucket_default_encrypts_what_arrives_without_headers() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ssedefault").await;
        let document = "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
        assert_eq!(Req::put(&name).query("encryption", "").body(document).send(gw).await.status, StatusCode::OK);
        let target = format!("{name}/obj");
        let put = Req::put(&target).body("default").send(gw).await;
        assert_eq!(put.header("x-amz-server-side-encryption"), "AES256", "{}", put.shown());
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.as_ref(), b"default");
        assert_eq!(got.header("x-amz-server-side-encryption"), "AES256");
    });
}

#[test]
fn an_encrypted_multipart_upload_is_listed_and_read_back_whole() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ssemp").await;
        let target = format!("{name}/big");
        let created = Req::post(&target).query("uploads", "").header("x-amz-server-side-encryption", "AES256").send(gw).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
        let upload = created.element("UploadId").expect("upload id");
        let first = Req::put(&target).query("partNumber", "1").query("uploadId", &upload).body(vec![b'x'; 5 * 1024 * 1024]).send(gw).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let second = Req::put(&target).query("partNumber", "2").query("uploadId", &upload).body("end").send(gw).await;
        assert_eq!(second.status, StatusCode::OK, "{}", second.shown());
        let parts = Req::get(&target).query("uploadId", &upload).send(gw).await;
        assert!(parts.text().contains(&format!("<Size>{}</Size>", 5 * 1024 * 1024)), "{}", parts.shown());
        let document = format!(
            "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{}</ETag></Part><Part><PartNumber>2</PartNumber><ETag>{}</ETag></Part></CompleteMultipartUpload>",
            first.header("etag"),
            second.header("etag")
        );
        let done = Req::post(&target).query("uploadId", &upload).body(document).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.len(), 5 * 1024 * 1024 + 3);
        assert_eq!(got.header("x-amz-server-side-encryption"), "AES256");
        let part = Req::get(&target).query("partNumber", "2").send(gw).await;
        assert_eq!(part.body.as_ref(), b"end", "{}", part.shown());
    });
}

#[test]
fn a_copy_decrypts_the_source_and_encrypts_the_target() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ssecopy").await;
        let source = format!("{name}/source");
        let put = with(Req::put(&source), &customer(3)).body("to be copied").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let source_keys: Vec<(&str, String)> = customer(3)
            .into_iter()
            .map(|(header, value)| (leak(&header.replace("server-side-encryption-customer", "copy-source-server-side-encryption-customer")), value))
            .collect();
        let copied = with(Req::put(&format!("{name}/target")).header("x-amz-copy-source", &format!("/{source}")).header("x-amz-server-side-encryption", "AES256"), &source_keys).send(gw).await;
        assert_eq!(copied.status, StatusCode::OK, "{}", copied.shown());
        let got = Req::get(&format!("{name}/target")).send(gw).await;
        assert_eq!(got.body.as_ref(), b"to be copied", "{}", got.shown());
        assert_eq!(got.header("x-amz-server-side-encryption"), "AES256");
        let without_key = Req::put(&format!("{name}/target2")).header("x-amz-copy-source", &format!("/{source}")).send(gw).await;
        assert!(without_key.status.is_client_error(), "{}", without_key.shown());
        let to_customer = with(Req::put(&format!("{name}/target3")).header("x-amz-copy-source", &format!("/{source}")), &source_keys);
        let to_customer = with(to_customer, &customer(4)).send(gw).await;
        assert_eq!(to_customer.status, StatusCode::OK, "{}", to_customer.shown());
        let back = with(Req::get(&format!("{name}/target3")), &customer(4)).send(gw).await;
        assert_eq!(back.body.as_ref(), b"to be copied", "{}", back.shown());
    });
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_string().into_boxed_str())
}
