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
