use super::*;

#[test]
fn the_identity_of_a_document_is_added_once() {
    let doc = "<Error><Code>AccessDenied</Code><Message>no</Message></Error>";
    let extra = identity_elements(doc, ("/b/k", "17", "node"));
    let patched = insert_before_end(doc, &extra);
    assert_eq!(
        patched,
        "<Error><Code>AccessDenied</Code><Message>no</Message><Resource>/b/k</Resource><RequestId>17</RequestId><HostId>node</HostId></Error>"
    );
    assert_eq!(identity_elements(&patched, ("/b/k", "18", "node")), "", "a document that has them keeps them");
}

#[test]
fn an_empty_host_id_and_a_text_that_is_no_document() {
    assert_eq!(identity_elements("", ("", "9", "")), "<RequestId>9</RequestId>");
    assert_eq!(insert_before_end("plain", "<RequestId>1</RequestId>"), "plain");
}

#[test]
fn a_control_character_of_a_path_is_dropped() {
    assert_eq!(escape("/b/\u{1}k\u{7f}"), "/b/k");
    assert_eq!(escape("a\tb"), "a\tb");
}

#[test]
fn markup_in_a_message_is_escaped() {
    let response = xml_response(StatusCode::BAD_REQUEST, "InvalidRequest", "a <b> & \"c\"", "");
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(response.headers().get(header::CONTENT_TYPE).unwrap(), "application/xml");
    assert_eq!(escape("a <b> & \"c\""), "a &lt;b&gt; &amp; &quot;c&quot;");
}
