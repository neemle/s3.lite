//! Objects stored compressed: the client sees the plain bytes, sizes and ranges, whatever the way in (put, multipart, copy).
use super::{run, Gateway, Req, Setup};
use http::StatusCode;

fn text(size: usize) -> Vec<u8> {
    let line = b"the quick brown fox jumps over the lazy dog 0123456789\n";
    line.iter().copied().cycle().take(size).collect()
}

#[test]
fn compressed_objects_read_back_as_written() {
    run(async {
        let gw = Gateway::start(Setup { compression: true, ..Setup::full() }).await;
        let name = gw.bucket_name("zip");
        assert_eq!(Req::put(&name).send(&gw).await.status, StatusCode::OK);
        let data = text(300_000);
        let target = format!("{name}/log.txt");
        let put = Req::put(&target).body(data.clone()).send(&gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let got = Req::get(&target).send(&gw).await;
        assert_eq!(got.body.as_ref(), data.as_slice());
        assert_eq!(got.header("content-length"), "300000");
        let head = Req::head(&target).send(&gw).await;
        assert_eq!(head.header("content-length"), "300000");
        let range = Req::get(&target).header("Range", "bytes=1000-1099").send(&gw).await;
        assert_eq!(range.body.as_ref(), &data[1000..1100]);
        let listed = Req::get(&name).query("list-type", "2").send(&gw).await;
        assert!(listed.text().contains("<Size>300000</Size>"), "{}", listed.shown());
        let attributes = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ObjectSize").send(&gw).await;
        assert_eq!(attributes.element("ObjectSize").as_deref(), Some("300000"), "{}", attributes.shown());

        let copy = Req::put(&format!("{name}/copy.txt")).header("x-amz-copy-source", &format!("/{target}")).send(&gw).await;
        assert_eq!(copy.status, StatusCode::OK, "{}", copy.shown());
        assert_eq!(Req::get(&format!("{name}/copy.txt")).send(&gw).await.body.as_ref(), data.as_slice());

        let small = Req::put(&format!("{name}/small.txt")).body("tiny").send(&gw).await;
        assert_eq!(small.status, StatusCode::OK);
        assert_eq!(Req::get(&format!("{name}/small.txt")).send(&gw).await.body.as_ref(), b"tiny");
    });
}

#[test]
fn compressed_and_encrypted_uploads_in_parts() {
    run(async {
        let gw = Gateway::start(Setup { compression: true, ..Setup::full() }).await;
        let name = gw.bucket_name("zipmp");
        assert_eq!(Req::put(&name).send(&gw).await.status, StatusCode::OK);
        let target = format!("{name}/big.txt");
        let created = Req::post(&target).query("uploads", "").header("x-amz-server-side-encryption", "AES256").send(&gw).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
        let upload = created.element("UploadId").unwrap();
        let first = text(5 * 1024 * 1024);
        let one = Req::put(&target).query("partNumber", "1").query("uploadId", &upload).body(first.clone()).send(&gw).await;
        assert_eq!(one.status, StatusCode::OK, "{}", one.shown());
        let two = Req::put(&target).query("partNumber", "2").query("uploadId", &upload).body("last part").send(&gw).await;
        assert_eq!(two.status, StatusCode::OK, "{}", two.shown());
        let listed = Req::get(&target).query("uploadId", &upload).send(&gw).await;
        assert!(listed.text().contains(&format!("<Size>{}</Size>", first.len())), "{}", listed.shown());
        let document = format!(
            "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{}</ETag></Part><Part><PartNumber>2</PartNumber><ETag>{}</ETag></Part></CompleteMultipartUpload>",
            one.header("etag"),
            two.header("etag")
        );
        let done = Req::post(&target).query("uploadId", &upload).body(document).send(&gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        let got = Req::get(&target).send(&gw).await;
        assert_eq!(got.body.len(), first.len() + 9);
        assert_eq!(&got.body[first.len()..], b"last part");
        let encrypted = Req::put(&format!("{name}/enc.txt")).header("x-amz-server-side-encryption", "AES256").body(text(200_000)).send(&gw).await;
        assert_eq!(encrypted.status, StatusCode::OK, "{}", encrypted.shown());
        assert_eq!(Req::get(&format!("{name}/enc.txt")).send(&gw).await.body.len(), 200_000);
    });
}
