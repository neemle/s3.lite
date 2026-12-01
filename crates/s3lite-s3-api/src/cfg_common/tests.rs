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
fn the_elements_that_are_ours_are_dropped_with_everything_in_them() {
    let xml = b"<?xml version=\"1.0\"?><!--note--><A><Ours>text<Deep><X>1</X></Deep></Ours><Ours/><Keep>1</Keep></A>";
    let clean = drop_elements(xml, &["Ours"]).expect("a document");
    assert_eq!(String::from_utf8(clean).expect("text"), "<A><Keep>1</Keep></A>");
    assert!(drop_elements(b"<A><B></A>", &[]).is_err(), "an end that does not match its start");
}

#[test]
fn a_configuration_is_written_as_xml_and_a_document_as_it_was_read() {
    let rules = CORSConfiguration { cors_rules: Vec::new() };
    assert!(String::from_utf8(to_xml(&rules)).expect("text").contains("CORSConfiguration"));
    assert!(!marshaled(&rules).is_empty());
    assert_eq!(b64(b"ab"), "YWI=");
    assert_eq!(malformed("why").code(), &s3s::S3ErrorCode::MalformedXML);
}

#[test]
fn strict_unit_stored_xml_drops_extension_elements_by_local_name() {
    let xml = br#"<A xmlns:x="urn:extension"><x:Ours><Nested>private</Nested></x:Ours><Keep>1</Keep></A>"#;
    let clean = drop_elements(xml, &["Ours"]).expect("valid namespaced document");
    assert_eq!(String::from_utf8(clean).expect("valid UTF-8"), "<A xmlns:x=\"urn:extension\"><Keep>1</Keep></A>");
}

#[test]
fn stored_cors_keeps_public_rules_after_removing_namespaced_extensions() {
    let stored = br#"<?xml version="1.0"?>
        <CORSConfiguration xmlns:ext="urn:stored-config">
            <ext:StorageHint/>
            <CORSRule>
                <ID>browser</ID>
                <AllowedOrigin>https://reports.example</AllowedOrigin>
                <ext:StorageHint><AllowedMethod>DELETE</AllowedMethod></ext:StorageHint>
                <AllowedMethod>GET</AllowedMethod>
                <AllowedMethod>HEAD</AllowedMethod>
                <AllowedHeader>x-amz-date</AllowedHeader>
                <ExposeHeader>ETag</ExposeHeader>
                <MaxAgeSeconds>120</MaxAgeSeconds>
            </CORSRule>
            <CORSRule>
                <AllowedOrigin>https://upload.example</AllowedOrigin>
                <AllowedMethod>PUT</AllowedMethod>
            </CORSRule>
        </CORSConfiguration>"#;
    let config = from_stored_xml::<CORSConfiguration>(stored, &["StorageHint"]).unwrap();
    assert_eq!(config.cors_rules.len(), 2);
    let browser = &config.cors_rules[0];
    assert_eq!(browser.id.as_deref(), Some("browser"));
    assert_eq!(browser.allowed_origins, ["https://reports.example"]);
    assert_eq!(browser.allowed_methods, ["GET", "HEAD"]);
    assert_eq!(browser.allowed_headers.as_deref(), Some(&["x-amz-date".to_owned()][..]));
    assert_eq!(browser.expose_headers.as_deref(), Some(&["ETag".to_owned()][..]));
    assert_eq!(browser.max_age_seconds, Some(120));
    let upload = &config.cors_rules[1];
    assert_eq!(upload.allowed_origins, ["https://upload.example"]);
    assert_eq!(upload.allowed_methods, ["PUT"]);
    assert!(upload.id.is_none() && upload.max_age_seconds.is_none());

    let response_xml = to_xml(&config);
    let response_text = std::str::from_utf8(&response_xml).unwrap();
    assert!(!response_text.contains("StorageHint"));
    assert!(response_text.contains("<AllowedMethod>HEAD</AllowedMethod>"));
}

#[test]
fn supplied_configuration_error_code_and_message_keep_the_base_http_status() {
    let error = api_error(ERR_MALFORMED_XML, Some("MalformedPolicy"), "A statement is incomplete".to_owned());
    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedPolicy);
    assert_eq!(error.message(), Some("A statement is incomplete"));
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));

    let xml = malformed("Missing CORS rule");
    assert_eq!(xml.code(), &s3s::S3ErrorCode::MalformedXML);
    assert_eq!(xml.message(), Some("Missing CORS rule"));
    assert_eq!(xml.status_code(), Some(http::StatusCode::BAD_REQUEST));
}
