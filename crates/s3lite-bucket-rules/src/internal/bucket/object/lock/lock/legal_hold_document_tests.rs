use crate::internal::bucket::object::lock::{LEGAL_HOLD_ON, parse_object_legal_hold};

#[test]
fn legal_hold_requires_the_document_element_to_close() {
    let truncated = b"<LegalHold><Status>ON</Status>";
    assert!(parse_object_legal_hold(&mut truncated.as_slice()).is_err());
    assert!(parse_object_legal_hold(&mut b"<LegalHold><!-- unfinished".as_slice()).is_err());
    assert!(parse_object_legal_hold(&mut b"<LegalHold/>".as_slice()).is_err());
    let complete = b"<LegalHold><!-- configured by retention policy --><Status>ON</Status></LegalHold>";
    assert_eq!(
        parse_object_legal_hold(&mut complete.as_slice()).unwrap().status,
        *LEGAL_HOLD_ON
    );
}
