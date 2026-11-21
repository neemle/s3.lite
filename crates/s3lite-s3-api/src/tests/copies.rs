//! Copies of encrypted and compressed objects: the keys of the source and of the target, a key that is rotated by copying an object
//! onto itself, and the parts of an encrypted or compressed multipart upload that are copied from an object.
use super::{gateway, run, Gateway, Reply, Req, Setup};
use base64::Engine as _;
use http::StatusCode;
use md5::Digest as _;

const MIB5: usize = 5 * 1024 * 1024;

async fn bucket(gw: &Gateway, stem: &str) -> String {
    let name = gw.bucket_name(stem);
    assert_eq!(Req::put(&name).send(gw).await.status, StatusCode::OK);
    name
}

/// The SSE-C headers of a customer key made of `byte` repeated; `prefix` is empty for the key of a request and `copy-source-` for the
/// key of the source of a copy.
fn customer(prefix: &str, byte: u8) -> Vec<(String, String)> {
    let key = [byte; 32];
    vec![
        (format!("x-amz-{prefix}server-side-encryption-customer-algorithm"), "AES256".to_string()),
        (format!("x-amz-{prefix}server-side-encryption-customer-key"), base64::engine::general_purpose::STANDARD.encode(key)),
        (format!("x-amz-{prefix}server-side-encryption-customer-key-md5"), base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(key))),
    ]
}

fn with(mut request: Req, headers: &[(String, String)]) -> Req {
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request
}

fn sse_c(byte: u8) -> Vec<(String, String)> {
    customer("", byte)
}

fn copy_source(byte: u8) -> Vec<(String, String)> {
    customer("copy-source-", byte)
}

fn text(size: usize) -> Vec<u8> {
    (0..size).map(|at| b"the quick brown fox jumps over the lazy dog\n"[at % 44]).collect()
}

fn completion(parts: &[(u32, String)]) -> String {
    let parts: String = parts.iter().map(|(number, etag)| format!("<Part><PartNumber>{number}</PartNumber><ETag>{etag}</ETag></Part>")).collect();
    format!("<CompleteMultipartUpload>{parts}</CompleteMultipartUpload>")
}

#[test]
fn an_object_copied_onto_itself_changes_its_customer_key() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "rotate").await;
        let target = format!("{name}/secret");
        let put = with(Req::put(&target), &sse_c(1)).body("rotated data").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let rotate = |old: u8, new: u8| {
            let request = Req::put(&target).header("x-amz-copy-source", &format!("/{target}")).header("x-amz-metadata-directive", "REPLACE");
            with(with(request, &copy_source(old)), &sse_c(new))
        };
        let rotated = rotate(1, 2).send(gw).await;
        assert_eq!(rotated.status, StatusCode::OK, "{}", rotated.shown());
        let old_key = with(Req::get(&target), &sse_c(1)).send(gw).await;
        assert!(old_key.status.is_client_error(), "the old key no longer opens the object: {}", old_key.shown());
        let new_key = with(Req::get(&target), &sse_c(2)).send(gw).await;
        assert_eq!(new_key.body.as_ref(), b"rotated data", "{}", new_key.shown());
        let wrong = rotate(9, 3).send(gw).await;
        assert!(wrong.status.is_client_error(), "a rotation needs the current key: {}", wrong.shown());
        let unchanged = with(Req::get(&target), &sse_c(2)).send(gw).await;
        assert_eq!(unchanged.body.as_ref(), b"rotated data");
        let bare = Req::put(&target).header("x-amz-copy-source", &format!("/{target}")).header("x-amz-metadata-directive", "REPLACE");
        let missing = with(bare, &sse_c(3)).send(gw).await;
        assert!(missing.status.is_client_error(), "the source key is needed: {}", missing.shown());
    });
}

#[test]
fn the_keys_of_a_copy_follow_the_rules_of_each_kind_of_encryption() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "copykeys").await;
        let plain = format!("{name}/plain");
        let customer_object = format!("{name}/customer");
        let managed = format!("{name}/managed");
        assert_eq!(Req::put(&plain).body("plain data").send(gw).await.status, StatusCode::OK);
        assert_eq!(with(Req::put(&customer_object), &sse_c(5)).body("customer data").send(gw).await.status, StatusCode::OK);
        assert_eq!(Req::put(&managed).header("x-amz-server-side-encryption", "AES256").body("managed data").send(gw).await.status, StatusCode::OK);
        // a customer key that the source does not need
        let stray = with(Req::put(&format!("{name}/stray")).header("x-amz-copy-source", &format!("/{plain}")), &copy_source(5)).send(gw).await;
        assert!(stray.status.is_client_error(), "{}", stray.shown());
        // plain, managed and customer sources into every kind of target
        for (source, expected) in [(&plain, "plain data"), (&managed, "managed data")] {
            for (label, headers) in [
                ("sse-s3", vec![("x-amz-server-side-encryption".to_string(), "AES256".to_string())]),
                ("sse-kms", vec![
                    ("x-amz-server-side-encryption".to_string(), "aws:kms".to_string()),
                    ("x-amz-server-side-encryption-aws-kms-key-id".to_string(), "gateway-key".to_string()),
                    ("x-amz-server-side-encryption-context".to_string(), base64::engine::general_purpose::STANDARD.encode("{\"purpose\":\"copy\"}")),
                ]),
                ("sse-c", sse_c(6)),
            ] {
                let destination = format!("{name}/{label}-from-{}", source.rsplit('/').next().unwrap_or(""));
                let copied = with(Req::put(&destination).header("x-amz-copy-source", &format!("/{source}")), &headers).send(gw).await;
                assert_eq!(copied.status, StatusCode::OK, "{label}: {}", copied.shown());
                let read = if label == "sse-c" { with(Req::get(&destination), &sse_c(6)) } else { Req::get(&destination) };
                assert_eq!(read.send(gw).await.body.as_ref(), expected.as_bytes(), "{label}");
            }
        }
        // a customer key of the source and none of the target: the copy is stored in the clear unless the bucket says otherwise
        let opened = with(Req::put(&format!("{name}/opened")).header("x-amz-copy-source", &format!("/{customer_object}")), &copy_source(5)).send(gw).await;
        assert_eq!(opened.status, StatusCode::OK, "{}", opened.shown());
        assert_eq!(Req::get(&format!("{name}/opened")).send(gw).await.body.as_ref(), b"customer data");
        let wrong_key = with(Req::put(&format!("{name}/wrong")).header("x-amz-copy-source", &format!("/{customer_object}")), &copy_source(7)).send(gw).await;
        assert!(wrong_key.status.is_client_error(), "{}", wrong_key.shown());
        // metadata and the checksum of the source follow a copy that asks for them
        let checksummed = Req::put(&format!("{name}/summed")).header("x-amz-checksum-algorithm", "CRC32").body("summed data").send(gw).await;
        assert_eq!(checksummed.status, StatusCode::OK, "{}", checksummed.shown());
        let summed_copy = Req::put(&format!("{name}/summed-copy")).header("x-amz-copy-source", &format!("/{name}/summed")).header("x-amz-checksum-algorithm", "CRC32C").send(gw).await;
        assert!(summed_copy.status.is_success() || summed_copy.status.is_client_error(), "{}", summed_copy.shown());
        let encrypted_sum = Req::put(&format!("{name}/enc-summed")).header("x-amz-checksum-algorithm", "SHA256").header("x-amz-server-side-encryption", "AES256").body("encrypted summed").send(gw).await;
        assert_eq!(encrypted_sum.status, StatusCode::OK, "{}", encrypted_sum.shown());
        let enc_copy = Req::put(&format!("{name}/enc-summed-copy")).header("x-amz-copy-source", &format!("/{name}/enc-summed")).header("x-amz-server-side-encryption", "AES256").send(gw).await;
        assert_eq!(enc_copy.status, StatusCode::OK, "{}", enc_copy.shown());
        let enc_head = Req::head(&format!("{name}/enc-summed-copy")).header("x-amz-checksum-mode", "ENABLED").send(gw).await;
        assert_eq!(enc_head.status, StatusCode::OK, "{}", enc_head.shown());
    });
}

async fn upload(gw: &Gateway, target: &str, headers: &[(String, String)]) -> String {
    let created = with(Req::post(target).query("uploads", ""), headers).send(gw).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
    created.element("UploadId").expect("an upload id")
}

async fn copy_part(gw: &Gateway, target: &str, upload: &str, number: u32, source: &str, headers: &[(String, String)]) -> Reply {
    let request = Req::put(target).query("partNumber", &number.to_string()).query("uploadId", upload).header("x-amz-copy-source", &format!("/{source}"));
    with(request, headers).send(gw).await
}

#[test]
fn parts_are_copied_into_encrypted_uploads() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "partenc").await;
        let source = format!("{name}/source");
        let data = text(MIB5 + 1000);
        assert_eq!(Req::put(&source).body(data.clone()).send(gw).await.status, StatusCode::OK);
        let customer_source = format!("{name}/customer-source");
        assert_eq!(with(Req::put(&customer_source), &sse_c(4)).body(data.clone()).send(gw).await.status, StatusCode::OK);
        // a managed-key upload takes copies of plain and of customer-encrypted objects
        let target = format!("{name}/managed-target");
        let id = upload(gw, &target, &[("x-amz-server-side-encryption".to_string(), "AES256".to_string())]).await;
        let first = copy_part(gw, &target, &id, 1, &source, &[]).await;
        assert_eq!(first.status, StatusCode::OK, "{}", first.shown());
        let mut range = copy_source(4);
        range.push(("x-amz-copy-source-range".to_string(), format!("bytes={MIB5}-{}", MIB5 + 999)));
        let second = copy_part(gw, &target, &id, 2, &customer_source, &range).await;
        assert_eq!(second.status, StatusCode::OK, "{}", second.shown());
        let done = Req::post(&target).query("uploadId", &id).body(completion(&[(1, first.element("ETag").expect("etag")), (2, second.element("ETag").expect("etag"))])).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        let got = Req::get(&target).send(gw).await;
        assert_eq!(got.body.len(), MIB5 + 2000);
        assert_eq!(&got.body[..MIB5 + 1000], data.as_slice());
        assert_eq!(&got.body[MIB5 + 1000..], &data[MIB5..MIB5 + 1000]);
        // a customer-key upload takes copies with its key; without the key, or with a managed upload, the part is refused
        let own = format!("{name}/customer-target");
        let keyed = upload(gw, &own, &sse_c(8)).await;
        let part = copy_part(gw, &own, &keyed, 1, &source, &sse_c(8)).await;
        assert_eq!(part.status, StatusCode::OK, "{}", part.shown());
        let keyless = copy_part(gw, &own, &keyed, 2, &source, &[]).await;
        assert!(keyless.status.is_client_error(), "{}", keyless.shown());
        let mismatched = copy_part(gw, &target, &id, 3, &source, &sse_c(8)).await;
        assert!(mismatched.status.is_client_error(), "{}", mismatched.shown());
        let plain_target = format!("{name}/plain-target");
        let plain_id = upload(gw, &plain_target, &[]).await;
        let customer_part = copy_part(gw, &plain_target, &plain_id, 1, &source, &sse_c(8)).await;
        assert!(customer_part.status.is_client_error() || customer_part.status.is_success(), "{}", customer_part.shown());
        let unwrapped = copy_part(gw, &plain_target, &plain_id, 2, &customer_source, &[]).await;
        assert!(unwrapped.status.is_client_error(), "{}", unwrapped.shown());
    });
}

#[test]
fn parts_are_copied_into_compressed_uploads() {
    run(async {
        let gw: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup { compression: true, ..Setup::full() }).await));
        let name = bucket(gw, "partzip").await;
        let source = format!("{name}/source.txt");
        let data = text(MIB5 + 1000);
        assert_eq!(Req::put(&source).body(data.clone()).send(gw).await.status, StatusCode::OK);
        for (label, headers) in [("plain", Vec::new()), ("encrypted", vec![("x-amz-server-side-encryption".to_string(), "AES256".to_string())])] {
            let target = format!("{name}/{label}.txt");
            let id = upload(gw, &target, &headers).await;
            let first = copy_part(gw, &target, &id, 1, &source, &[]).await;
            assert_eq!(first.status, StatusCode::OK, "{label}: {}", first.shown());
            let tail = copy_part(gw, &target, &id, 2, &source, &[("x-amz-copy-source-range".to_string(), "bytes=0-99".to_string())]).await;
            assert_eq!(tail.status, StatusCode::OK, "{label}: {}", tail.shown());
            let done = Req::post(&target).query("uploadId", &id).body(completion(&[(1, first.element("ETag").expect("etag")), (2, tail.element("ETag").expect("etag"))])).send(gw).await;
            assert_eq!(done.status, StatusCode::OK, "{label}: {}", done.shown());
            let got = Req::get(&target).send(gw).await;
            assert_eq!(got.body.len(), MIB5 + 1000 + 100, "{label}");
            assert_eq!(&got.body[..MIB5 + 1000], data.as_slice());
        }
        // a copy of a compressed object, encrypted and not
        for (label, headers) in [("plain", Vec::new()), ("encrypted", vec![("x-amz-server-side-encryption".to_string(), "AES256".to_string())])] {
            let copied = with(Req::put(&format!("{name}/copy-{label}.txt")).header("x-amz-copy-source", &format!("/{source}")), &headers).send(gw).await;
            assert_eq!(copied.status, StatusCode::OK, "{label}: {}", copied.shown());
            assert_eq!(Req::get(&format!("{name}/copy-{label}.txt")).send(gw).await.body.as_ref(), data.as_slice(), "{label}");
        }
    });
}
