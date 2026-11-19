//! Less common paths of the object operations: storage classes, checksums of multipart uploads, conditional copies,
//! the attributes of a multipart object and the answers for versions that are delete markers.
use super::{gateway, run, Gateway, Req};
use base64::Engine as _;
use http::StatusCode;

/// The base64 CRC-32 of `data`, the way a client states the checksum of a part.
fn crc32_of(data: &[u8]) -> String {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    base64::engine::general_purpose::STANDARD.encode((!crc).to_be_bytes())
}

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

#[test]
fn a_reduced_redundancy_object_says_so() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "class").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).header("x-amz-storage-class", "REDUCED_REDUNDANCY").body("rrs").send(gw).await;
        assert_eq!(put.status, StatusCode::OK, "{}", put.shown());
        let head = Req::head(&target).send(gw).await;
        assert_eq!(head.header("x-amz-storage-class"), "REDUCED_REDUNDANCY");
        let listed = Req::get(&name).query("list-type", "2").send(gw).await;
        assert!(listed.text().contains("<StorageClass>REDUCED_REDUNDANCY</StorageClass>"), "{}", listed.shown());
        let standard = Req::put(&format!("{name}/std")).header("x-amz-storage-class", "STANDARD").body("std").send(gw).await;
        assert_eq!(standard.status, StatusCode::OK);
    });
}

#[test]
fn a_multipart_upload_with_a_checksum_algorithm_reports_it_everywhere() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "mpcrc").await;
        let target = format!("{name}/obj");
        let created = Req::post(&target).query("uploads", "").header("x-amz-checksum-algorithm", "CRC32").header("x-amz-checksum-type", "COMPOSITE").send(gw).await;
        assert_eq!(created.status, StatusCode::OK, "{}", created.shown());
        let upload = created.element("UploadId").unwrap();
        let first = vec![b'a'; 5 * 1024 * 1024];
        let crc_one = crc32_of(&first);
        let one = Req::put(&target).query("partNumber", "1").query("uploadId", &upload).header("x-amz-checksum-crc32", &crc_one).body(first).send(gw).await;
        assert_eq!(one.status, StatusCode::OK, "{}", one.shown());
        let crc_two = crc32_of(b"tail");
        let two = Req::put(&target).query("partNumber", "2").query("uploadId", &upload).header("x-amz-checksum-crc32", &crc_two).body("tail").send(gw).await;
        assert_eq!(two.status, StatusCode::OK, "{}", two.shown());
        let parts = Req::get(&target).query("uploadId", &upload).send(gw).await;
        assert!(parts.text().contains("<ChecksumCRC32>"), "{}", parts.shown());
        let document = format!(
            "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>{}</ETag><ChecksumCRC32>{crc_one}</ChecksumCRC32></Part><Part><PartNumber>2</PartNumber><ETag>{}</ETag><ChecksumCRC32>{crc_two}</ChecksumCRC32></Part></CompleteMultipartUpload>",
            one.header("etag"),
            two.header("etag")
        );
        let done = Req::post(&target).query("uploadId", &upload).body(document).send(gw).await;
        assert_eq!(done.status, StatusCode::OK, "{}", done.shown());
        let attributes = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "Checksum,ObjectParts,ETag").send(gw).await;
        assert_eq!(attributes.status, StatusCode::OK, "{}", attributes.shown());
        assert_eq!(attributes.element("PartsCount").as_deref(), Some("2"), "{}", attributes.shown());
        let paged = Req::get(&target).query("attributes", "").header("x-amz-max-parts", "1").header("x-amz-object-attributes", "ObjectParts").send(gw).await;
        assert_eq!(paged.status, StatusCode::OK, "{}", paged.shown());
        let bad_max = Req::get(&target).query("attributes", "").header("x-amz-max-parts", "-1").header("x-amz-object-attributes", "ObjectParts").send(gw).await;
        assert!(bad_max.status.is_client_error(), "{}", bad_max.shown());
        let bad_marker = Req::get(&target).query("attributes", "").header("x-amz-part-number-marker", "-1").header("x-amz-object-attributes", "ObjectParts").send(gw).await;
        assert!(bad_marker.status.is_client_error(), "{}", bad_marker.shown());
        let head = Req::head(&target).header("x-amz-checksum-mode", "ENABLED").send(gw).await;
        assert_eq!(head.status, StatusCode::OK, "{}", head.shown());
        let wrong = Req::post(&format!("{name}/other")).query("uploads", "").header("x-amz-checksum-algorithm", "NOPE").send(gw).await;
        assert!(wrong.status.is_client_error(), "{}", wrong.shown());
    });
}

#[test]
fn conditional_copies_follow_the_validators_of_the_source() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "ccopy").await;
        let source = format!("{name}/source");
        let put = Req::put(&source).body("source").send(gw).await;
        let etag = put.header("etag").to_string();
        let copy = |to: &str| Req::put(&format!("{name}/{to}")).header("x-amz-copy-source", &format!("/{source}"));
        let ok = copy("a").header("x-amz-copy-source-if-match", &etag).send(gw).await;
        assert_eq!(ok.status, StatusCode::OK, "{}", ok.shown());
        let none_match = copy("b").header("x-amz-copy-source-if-none-match", &etag).send(gw).await;
        assert_eq!(none_match.status, StatusCode::PRECONDITION_FAILED, "{}", none_match.shown());
        let modified = copy("c").header("x-amz-copy-source-if-modified-since", "Wed, 21 Oct 2037 07:28:00 GMT").send(gw).await;
        assert_eq!(modified.status, StatusCode::PRECONDITION_FAILED, "{}", modified.shown());
        let unmodified = copy("d").header("x-amz-copy-source-if-unmodified-since", "Wed, 21 Oct 2037 07:28:00 GMT").send(gw).await;
        assert_eq!(unmodified.status, StatusCode::OK, "{}", unmodified.shown());
        let ranged_part = Req::put(&format!("{name}/e")).query("partNumber", "1").query("uploadId", "nope").header("x-amz-copy-source", &format!("/{source}")).header("x-amz-copy-source-range", "bytes=0-2").send(gw).await;
        assert_eq!(ranged_part.error_code(), "NoSuchUpload", "{}", ranged_part.shown());
        let bad_directive = copy("g").header("x-amz-tagging-directive", "MERGE").send(gw).await;
        assert!(bad_directive.status.is_client_error(), "{}", bad_directive.shown());
    });
}

#[test]
fn a_delete_marker_answers_for_the_latest_version_and_refuses_a_read_of_itself() {
    run(async {
        let gw = gateway().await;
        let name = versioned(gw, "marker").await;
        let target = format!("{name}/obj");
        let put = Req::put(&target).body("kept").send(gw).await;
        let version = put.header("x-amz-version-id").to_string();
        let marker = Req::delete(&target).send(gw).await;
        let marker_id = marker.header("x-amz-version-id").to_string();
        let get = Req::get(&target).send(gw).await;
        assert_eq!(get.status, StatusCode::NOT_FOUND, "{}", get.shown());
        assert_eq!(get.header("x-amz-delete-marker"), "true");
        let head_marker = Req::head(&target).query("versionId", &marker_id).send(gw).await;
        assert_eq!(head_marker.status, StatusCode::METHOD_NOT_ALLOWED, "{}", head_marker.shown());
        let old = Req::get(&target).query("versionId", &version).send(gw).await;
        assert_eq!(old.body.as_ref(), b"kept");
        let attributes = Req::get(&target).query("attributes", "").header("x-amz-object-attributes", "ETag").send(gw).await;
        assert!(attributes.status.is_client_error(), "{}", attributes.shown());
        let tags = Req::get(&target).query("tagging", "").send(gw).await;
        assert!(tags.status.is_client_error(), "{}", tags.shown());
        let copy = Req::put(&format!("{name}/copy")).header("x-amz-copy-source", &format!("/{target}")).send(gw).await;
        assert!(copy.status.is_client_error(), "{}", copy.shown());
        let copy_marker = Req::put(&format!("{name}/copy2")).header("x-amz-copy-source", &format!("/{target}?versionId={marker_id}")).send(gw).await;
        assert!(copy_marker.status.is_client_error(), "{}", copy_marker.shown());
    });
}

#[test]
fn a_select_over_json_lines_and_the_refusals_of_a_select() {
    run(async {
        let gw = gateway().await;
        let name = bucket(gw, "selectjson").await;
        let target = format!("{name}/data.json");
        assert_eq!(Req::put(&target).body("{\"id\":1,\"name\":\"ann\"}\n{\"id\":2,\"name\":\"bob\"}\n").send(gw).await.status, StatusCode::OK);
        let request = "<SelectObjectContentRequest><Expression>SELECT s.name FROM S3Object s WHERE s.id = 2</Expression><ExpressionType>SQL</ExpressionType>\
                       <InputSerialization><JSON><Type>LINES</Type></JSON></InputSerialization>\
                       <OutputSerialization><JSON></JSON></OutputSerialization></SelectObjectContentRequest>";
        let reply = Req::post(&target).query("select", "").query("select-type", "2").body(request).send(gw).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.shown());
        assert!(reply.text().contains("bob"), "{}", reply.shown());
        let ranged = Req::post(&target).query("select", "").query("select-type", "2").header("Range", "bytes=0-5").body(request).send(gw).await;
        assert!(ranged.status.is_client_error(), "{}", ranged.shown());
        let absent = Req::post(&format!("{name}/absent")).query("select", "").query("select-type", "2").body(request).send(gw).await;
        assert!(absent.status.is_client_error(), "{}", absent.shown());
        let no_body = Req::post(&target).query("select", "").query("select-type", "2").send(gw).await;
        assert!(no_body.status.is_client_error(), "{}", no_body.shown());
    });
}
