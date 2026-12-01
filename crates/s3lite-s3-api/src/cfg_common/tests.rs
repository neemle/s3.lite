use super::*;
use s3s::dto::CORSConfiguration;

#[test]
fn a_stored_document_that_cannot_be_read_is_an_internal_error_that_says_why() {
    for xml in [&b"<CORSConfiguration><"[..], b"<Other><A/></Other>", b"<CORSConfiguration/><CORSConfiguration/>"] {
        let error = from_stored_xml::<CORSConfiguration>(xml, &[]).err().expect("the document is not readable");
        assert_eq!(*error.code(), s3s::S3ErrorCode::InternalError);
        assert!(error.message().is_some_and(|message| message.starts_with("stored configuration is not readable")), "{error:?}");
    }
    let _ = from_stored_xml::<CORSConfiguration>(b"<CORSConfiguration/>", &[]);
}

#[test]
fn a_second_document_in_stored_configuration_is_rejected() {
    let valid = b"<CORSConfiguration><CORSRule><AllowedMethod>GET</AllowedMethod><AllowedOrigin>*</AllowedOrigin></CORSRule></CORSConfiguration>";
    assert!(from_stored_xml::<CORSConfiguration>(valid, &[]).is_ok());
    let mut trailing = valid.to_vec();
    trailing.extend_from_slice(valid);

    let error = from_stored_xml::<CORSConfiguration>(&trailing, &[]).unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert!(error.message().unwrap().starts_with("stored configuration is not readable"));
}

#[test]
fn the_elements_that_are_ours_are_dropped_with_everything_in_them() {
    let xml = b"<?xml version=\"1.0\"?><!--note--><A><Ours>text<Deep><X>1</X></Deep></Ours><Ours/><Keep>1</Keep><Preserve/></A>";
    let clean = drop_elements(xml, &["Ours"]).expect("a document");
    assert_eq!(String::from_utf8(clean).expect("text"), "<A><Keep>1</Keep><Preserve/></A>");
    assert!(drop_elements(b"<A><B></A>", &[]).is_err(), "an end that does not match its start");
}

#[test]
fn the_stored_only_lifecycle_rule_removes_its_empty_children_too() {
    let xml = b"<LifecycleConfiguration><Rule><AllVersionsExpiration><Filter/></AllVersionsExpiration><Status>Enabled</Status></Rule></LifecycleConfiguration>";

    let clean = drop_elements(xml, &["AllVersionsExpiration"]).unwrap();

    assert_eq!(
        clean,
        b"<LifecycleConfiguration><Rule><Status>Enabled</Status></Rule></LifecycleConfiguration>"
    );
}

#[test]
fn a_configuration_is_written_as_xml_and_a_document_as_it_was_read() {
    let rules = CORSConfiguration { cors_rules: Vec::new() };
    assert!(String::from_utf8(to_xml(&rules)).expect("text").contains("CORSConfiguration"));
    assert!(!marshaled(&rules).is_empty());
    assert_eq!(b64(b"ab"), "YWI=");
    assert_eq!(malformed("why").code(), &s3s::S3ErrorCode::MalformedXML);
}

#[tokio::test]
async fn bucket_configuration_operations_do_not_load_or_write_documents_for_a_missing_bucket() {
    use crate::ctx::Prepared;
    use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
    use axum::body::Body;
    use http::{Method, StatusCode};
    use md5::{Digest, Md5};
    use s3lite_types::cmd::BucketNotFound;
    use tower::ServiceExt as _;

    for (resource, methods, xml) in [
        ("cors", &[Method::GET, Method::PUT, Method::DELETE][..],
            "<CORSConfiguration><CORSRule><AllowedOrigin>https://app.example</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"),
        ("encryption", &[Method::GET, Method::PUT, Method::DELETE][..],
            "<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"),
        ("policy", &[Method::GET, Method::PUT, Method::DELETE][..],
            r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::records/*"}]}"#),
        ("lifecycle", &[Method::GET, Method::DELETE][..], ""),
        ("notification", &[Method::GET, Method::PUT][..], "<NotificationConfiguration/>"),
    ] {
        let uri = format!("/records?{resource}");
        for method in methods {
            let (setup, objects, metadata) = request_with_metadata(
                "BucketConfiguration", ("records", ""), method.clone(), &uri, headers(&[]), (),
                ScriptedObjects {
                    bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "records".into(), ..Default::default() }.into())),
                    ..Default::default()
                },
                ScriptPolicy::default(), ScriptMetadata::default(),
            );
            let state = Prepared::of(&setup.extensions).state;
            let mut request = http::Request::builder().method(method.clone()).uri(&uri).header("host", "s3.example");
            let body = if *method == Method::PUT {
                let content_type = if resource == "policy" { "application/json" } else { "application/xml" };
                request = request.header("content-type", content_type).header("content-length", xml.len())
                    .header("content-md5", b64(&Md5::digest(xml.as_bytes())));
                Body::from(xml)
            } else {
                Body::empty()
            };

            let response = crate::stack::build(state, crate::front::service(state))
                .oneshot(request.body(body).unwrap()).await.unwrap();

            let status = response.status();
            let document = axum::body::to_bytes(response.into_body(), 4096).await.unwrap();
            let text = String::from_utf8_lossy(&document);
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {text}");
            assert!(text.contains("<Code>NoSuchBucket</Code>"), "{method} {uri}: {text}");
            assert_eq!(objects.asked(), ["get_bucket_info records"]);
            // The request envelope checks the resident bucket cache for statistics.
            assert_eq!(*metadata.calls.lock(), ["get_value"], "{method} {uri}");
            assert!(metadata.written.lock().is_empty());
        }
    }
}
