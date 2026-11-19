//! The XML of a request: a request that uses every construct of the syntax is read, and the same request cut, with a byte
//! removed or with a byte of every kind in its place is either read or refused with a message, never a panic.
use s3lite_s3select::internal::s3select::new_s3_select;
use s3lite_testkit::catch_panic;
use std::io::Cursor;

const REQUEST: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!-- a comment --><SelectObjectContentRequest xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\" a='b'>",
    "<Expression><![CDATA[select * from s3object s where s.a < 5 and s.b = 'x']]> and s.c = '&#65;&#x41;&amp;&lt;'</Expression>",
    "<ExpressionType>SQL</ExpressionType>",
    "<InputSerialization><CompressionType>NONE</CompressionType><CSV><FileHeaderInfo>USE</FileHeaderInfo><RecordDelimiter>&#10;</RecordDelimiter>",
    "<FieldDelimiter>,</FieldDelimiter><Comments>#</Comments></CSV></InputSerialization>",
    "<OutputSerialization><JSON><RecordDelimiter>\n</RecordDelimiter></JSON></OutputSerialization>",
    "<RequestProgress><Enabled>TRUE</Enabled></RequestProgress><ScanRange><Start>1</Start><End>5</End></ScanRange>",
    "<?target data?><x:Extra xmlns:x=\"urn:x\"><x:Deeper/></x:Extra></SelectObjectContentRequest>",
);

/// What a byte of the request is replaced with: the characters the syntax is made of, line ends, a byte that is not text
/// and the first byte of a character that is cut.
const REPLACEMENTS: &[u8] = b"<>&\"'/!-?]; \n\r:=[\x00\xff\xc3\xe2";

fn read(bytes: &[u8]) -> Result<(), String> {
    match catch_panic(|| new_s3_select(&mut Cursor::new(bytes.to_vec())).map(|_| ())) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(error.to_string()),
        Err(message) => panic!("{:?} panicked: {message}", String::from_utf8_lossy(bytes)),
    }
}

#[test]
fn a_request_with_every_construct_of_xml_is_read() {
    read(REQUEST.as_bytes()).unwrap();
}

#[test]
fn a_request_cut_changed_or_shortened_at_every_byte_is_read_or_refused() {
    let bytes = REQUEST.as_bytes();
    let (mut accepted, mut refused) = (0, 0);
    let mut count = |outcome: Result<(), String>| match outcome {
        Ok(()) => accepted += 1,
        Err(message) => {
            assert!(!message.is_empty());
            refused += 1;
        }
    };
    for at in 0..bytes.len() {
        count(read(&bytes[..at]));
        let mut removed = bytes.to_vec();
        removed.remove(at);
        count(read(&removed));
        for &replacement in REPLACEMENTS {
            let mut changed = bytes.to_vec();
            changed[at] = replacement;
            count(read(&changed));
        }
    }
    assert!(accepted > 100 && refused > 1000, "{accepted} accepted, {refused} refused");
}

#[test]
fn names_namespaces_and_references_of_a_request() {
    let wrap = |inner: &str| format!("<SelectObjectContentRequest>{inner}</SelectObjectContentRequest>");
    for inner in [
        "<Expression>select 1</Expression>&#xD800;",
        "<Expression>select 1</Expression>&unknown;",
        "<Expression>select 1</Expression>&#99999999;",
        "<Expression>select 1</Expression><x:y xmlns:x=\"urn:x\" xmlns=\"\" xml:lang=\"en\"/>",
        "<Expression>select 1</Expression><a b=\"1\" b=\"2\"/>",
        "<Expression>select 1</Expression><a b=1/>",
        "<Expression>select 1</Expression><a b/>",
        "<Expression>select 1</Expression><1a/>",
        "<Expression>select 1</Expression><a:/>",
        "<Expression>select 1</Expression></a>",
        "<Expression>select 1</Expression><!-- bad -- comment -->",
        "<Expression>select 1</Expression><![CDATA[never ends",
        "<Expression>select 1</Expression><!DOCTYPE x>",
        "<Expression>select 1</Expression><?xml version=\"1.0\"?>",
        "<Expression>select 1</Expression><?>",
        "<Expression>select 1</Expression><? x",
        "<Expression>\u{1}</Expression>",
        "<Expression>]]></Expression>",
    ] {
        let _ = read(wrap(inner).as_bytes());
    }
}

#[test]
fn unusual_markup_that_is_valid_is_read() {
    for extra in [
        // an element named like the name space attribute
        "<xmlns>x</xmlns>",
        // a name space prefix declared again inside of an element that declares it
        "<a xmlns:x=\"urn:1\"><b xmlns:x=\"urn:2\"><x:c/></b><x:d/></a>",
        // a comment with dashes inside of a directive
        "<!DOCTYPE x <!-- a - b -- c --> >",
        // a directive that has `<` but not a comment inside
        "<!DOCTYPE x <!ELEMENT y> >",
        // the processing instruction of the document with an empty encoding at its end
        "<?xml version=\"1.0\" encoding=?>",
        "<?xml version=\"1.0\" encoding=\"\"?>",
    ] {
        let request = REQUEST.replace("</SelectObjectContentRequest>", &format!("{extra}</SelectObjectContentRequest>"));
        assert_eq!(read(request.as_bytes()), Ok(()), "{extra}");
    }
}

#[test]
fn markup_that_ends_inside_of_a_construct_is_refused() {
    for cut in ["<!DOCTYPE x <!-", "<!DOCTYPE x <!-- c", "<!DOCTYPE x <!-- c -", "<a b", "<a b ", "<a b=", "<a b=\"x", "<a b='", "<a/", "<a b=\"\"/"] {
        let request = REQUEST.replace("</SelectObjectContentRequest>", cut);
        assert!(read(request.as_bytes()).is_err(), "{cut}");
    }
}

#[test]
fn a_json_type_that_is_cut_is_refused() {
    for body in ["<SelectObjectContentRequest><InputSerialization><JSON><Type>DOCUMENT", "<SelectObjectContentRequest><InputSerialization><JSON><Type>DOC<x"] {
        assert!(read(body.as_bytes()).is_err(), "{body}");
    }
}
