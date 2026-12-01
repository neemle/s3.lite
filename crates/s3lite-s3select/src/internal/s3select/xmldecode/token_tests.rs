use super::decoder::{Attr, Decoder, Name, Token, XmlErr};

fn tokens(xml: &[u8]) -> Result<Vec<Token>, XmlErr> {
    let mut decoder = Decoder::new(xml);
    let mut result = Vec::new();
    loop {
        match decoder.token() {
            Ok(token) => result.push(token),
            Err(XmlErr::Eof) => return Ok(result),
            Err(error) => return Err(error),
        }
    }
}

fn name(space: &str, local: &str) -> Name {
    Name {
        space: space.into(),
        local: local.into(),
    }
}

#[test]
fn prefixed_children_restore_the_outer_namespace_when_their_scope_ends() {
    let xml = br#"<r xmlns="urn:root" xmlns:p="urn:outer" id='1' xml:lang="en" p:label="x"><p:item xmlns:p="urn:inner"/><p:item/><xmlns/><q:item/></r>"#;
    let decoded = tokens(xml).unwrap();
    let Token::StartElement(root) = &decoded[0] else {
        panic!("root start: {:?}", decoded[0])
    };
    assert_eq!(
        root.attr,
        [
            Attr {
                name: name("", "xmlns"),
                value: "urn:root".into()
            },
            Attr {
                name: name("xmlns", "p"),
                value: "urn:outer".into()
            },
            Attr {
                name: name("", "id"),
                value: "1".into()
            },
            Attr {
                name: name("http://www.w3.org/XML/1998/namespace", "lang"),
                value: "en".into()
            },
            Attr {
                name: name("urn:outer", "label"),
                value: "x".into()
            },
        ]
    );

    let tag_names: Vec<_> = decoded
        .iter()
        .map(|token| match token {
            Token::StartElement(element) => (true, element.name.clone()),
            Token::EndElement(element) => (false, element.name.clone()),
            other => panic!("unexpected token: {other:?}"),
        })
        .collect();
    assert_eq!(
        tag_names,
        [
            (true, name("urn:root", "r")),
            (true, name("urn:inner", "item")),
            (false, name("urn:inner", "item")),
            (true, name("urn:outer", "item")),
            (false, name("urn:outer", "item")),
            (true, name("", "xmlns")),
            (false, name("", "xmlns")),
            (true, name("q", "item")),
            (false, name("q", "item")),
            (false, name("urn:root", "r")),
        ]
    );
}

#[test]
fn text_expands_entities_and_normalizes_literal_line_ends_while_cdata_keeps_markup() {
    let xml = "<t>\r\n&lt;&gt;&amp;&apos;&quot; &#xe9;&#X;</t>";
    // An uppercase X is not the hexadecimal introducer in XML.
    assert_eq!(
        tokens(xml.as_bytes()).unwrap_err(),
        XmlErr::Syntax {
            msg: "invalid character entity &# (no semicolon)".into(),
            line: 2
        },
    );
    let xml = "<t a=\"]]> &quot;\rB\">\r\n&lt;&gt;&amp;&apos;&quot; &#xe9;&#x4E2D;&#128512;&#xD800;<![CDATA[< &amp;]]></t>";
    let decoded = tokens(xml.as_bytes()).unwrap();
    let Token::StartElement(tag) = &decoded[0] else {
        panic!("start tag expected")
    };
    assert_eq!(tag.attr[0].value, "]]> \"\nB");
    assert_eq!(decoded[1], Token::CharData("\n<>&'\" é中😀�".as_bytes().to_vec()));
    assert_eq!(decoded[2], Token::CharData(b"< &amp;".to_vec()));
}

#[test]
fn declaration_instructions_and_nested_directives_are_returned_before_the_root() {
    let xml = br#"<?xml version='1.0' encoding="uTf-8"?><?handler check?value?><!DOCTYPE r [<!ELEMENT r ANY> <!ENTITY one ">"> <!ENTITY two '<'> <!-- one - two -- three --> ]><r/>"#;
    let decoded = tokens(xml).unwrap();
    assert_eq!(
        decoded[0],
        Token::ProcInst("xml".into(), b"version='1.0' encoding=\"uTf-8\"".to_vec())
    );
    assert_eq!(decoded[1], Token::ProcInst("handler".into(), b"check?value".to_vec()));
    assert_eq!(
        decoded[2],
        Token::Directive(b"DOCTYPE r [<!ELEMENT r ANY> <!ENTITY one \">\"> <!ENTITY two '<'>   ]".to_vec())
    );
    assert!(matches!(&decoded[3], Token::StartElement(tag) if tag.name.local == "r"));
    assert!(matches!(&decoded[4], Token::EndElement(tag) if tag.name.local == "r"));
}

#[test]
fn declaration_parameters_without_a_quoted_value_leave_defaults_in_effect() {
    for data in ["", "version=x", "encoding=", "encoding='UTF-16"] {
        let xml = if data.is_empty() {
            "<?xml?><r/>".to_owned()
        } else {
            format!("<?xml {data}?><r/>")
        };
        let decoded = tokens(xml.as_bytes()).unwrap();
        assert_eq!(decoded[0], Token::ProcInst("xml".into(), data.as_bytes().to_vec()));
        assert!(matches!(&decoded[1], Token::StartElement(tag) if tag.name.local == "r"));
    }
}

#[test]
fn unicode_names_and_empty_prefix_or_local_parts_follow_xml_name_rules() {
    let decoded = tokens("<é中><:leading/><trailing:/>]x ]]x</é中>".as_bytes()).unwrap();
    assert!(matches!(&decoded[0], Token::StartElement(tag) if tag.name == name("", "é中")));
    assert!(matches!(&decoded[1], Token::StartElement(tag) if tag.name == name("", ":leading")));
    assert!(matches!(&decoded[3], Token::StartElement(tag) if tag.name == name("", "trailing:")));
    assert_eq!(decoded[5], Token::CharData(b"]x ]]x".to_vec()));
    assert!(matches!(&decoded[6], Token::EndElement(tag) if tag.name == name("", "é中")));
}

#[test]
fn unsupported_xml_versions_and_encodings_have_distinct_errors() {
    for (input, message) in [
        (
            r#"<?xml version="1.1"?><r/>"#,
            "xml: unsupported version \"1.1\"; only version 1.0 is supported",
        ),
        (
            r#"<?xml encoding='UTF-16'?><r/>"#,
            "xml: encoding \"UTF-16\" declared but Decoder.CharsetReader is nil",
        ),
    ] {
        assert_eq!(tokens(input.as_bytes()).unwrap_err(), XmlErr::Other(message.into()), "{input}");
    }
}

#[test]
fn markup_errors_identify_the_construct_that_was_incomplete_or_invalid() {
    for (xml, message) in [
        ("<? ?>", "expected target name after <?"),
        ("<?", "unexpected EOF"),
        ("<?1 x?>", "invalid XML name: 1"),
        ("<?xml", "unexpected EOF"),
        ("<?xml ", "unexpected EOF"),
        ("<!", "unexpected EOF"),
        ("<!-", "unexpected EOF"),
        ("<!-x>", "invalid sequence <!- not part of <!--"),
        ("<!-- x -- y -->", "invalid sequence \"--\" not allowed in comments"),
        ("<!-- comment", "unexpected EOF"),
        ("<![CD", "unexpected EOF"),
        ("<![BOGUS[hello]]>", "invalid <![ sequence"),
        ("<![CDATA[unfinished", "unexpected EOF in CDATA section"),
        ("<!DOCTYPE r <!--unfinished", "unexpected EOF"),
        ("<!DOCTYPE r <!-", "unexpected EOF"),
        ("<!DOCTYPE r <!ELEM", "unexpected EOF"),
        ("< >", "expected element name after <"),
        ("<1/>", "invalid XML name: 1"),
        ("<r/s>", "expected /> in element"),
        ("<r /", "unexpected EOF"),
        ("<r @a='v'/>", "expected attribute name in element"),
        ("<r 1='v'/>", "invalid XML name: 1"),
        ("<r a ", "unexpected EOF"),
        ("<r a=", "unexpected EOF"),
        ("<r a/>", "attribute name without = in element"),
        ("<r a=no/>", "unquoted or missing attribute value in element"),
        ("<r a='<'/>", "unescaped < inside quoted string"),
        ("<r a='never ends", "unexpected EOF"),
        ("</ >", "expected element name after </"),
        ("</r ", "unexpected EOF"),
        ("</1>", "invalid XML name: 1"),
        ("</r extra>", "invalid characters between </r and >"),
        ("</r>", "unexpected end element </r>"),
        ("<r>x</q>", "element <r> closed by </q>"),
        ("<p:r></q:r>", "element <r> in space p closed by </r> in space q"),
        ("<p:r></r>", "element <r> in space p closed by </r> in space \"\""),
        ("<p:q:r/>", "expected element name after <"),
    ] {
        assert_eq!(
            tokens(xml.as_bytes()).unwrap_err(),
            XmlErr::Syntax {
                msg: message.into(),
                line: 1
            },
            "{xml}"
        );
    }
}

#[test]
fn text_reports_illegal_runes_and_incomplete_or_unknown_entities() {
    for (text, message) in [
        (&b"<r>]]></r>"[..], "unescaped ]]> not in CDATA section"),
        (&b"<r>\xff</r>"[..], "invalid UTF-8"),
        (&b"<r>\xe2(</r>"[..], "invalid UTF-8"),
        (&b"<r>\x01</r>"[..], "illegal character code U+0001"),
        (&b"<r>&bogus;</r>"[..], "invalid character entity &bogus;"),
        (&b"<r>&;</r>"[..], "invalid character entity &;"),
        (&b"<r>&amp x</r>"[..], "invalid character entity &amp (no semicolon)"),
        (&b"<r>&#123x</r>"[..], "invalid character entity &#123 (no semicolon)"),
        (&b"<r>&#x110000;</r>"[..], "invalid character entity &#x110000;"),
        (&b"<r>&"[..], "unexpected EOF"),
        (&b"<r>&amp"[..], "unexpected EOF"),
        (&b"<r>&#"[..], "unexpected EOF"),
        (&b"<r>&#x"[..], "unexpected EOF"),
        (&b"<r>&#1"[..], "unexpected EOF"),
    ] {
        assert_eq!(
            tokens(text).unwrap_err(),
            XmlErr::Syntax {
                msg: message.into(),
                line: 1
            },
            "{text:?}"
        );
    }

    let mut decoder = Decoder::new(b"<root>\n");
    assert!(matches!(decoder.token(), Ok(Token::StartElement(_))));
    assert_eq!(decoder.token().unwrap(), Token::CharData(b"\n".to_vec()));
    assert_eq!(
        decoder.token(),
        Err(XmlErr::Syntax {
            msg: "unexpected EOF".into(),
            line: 2
        })
    );
}

#[test]
fn field_decoder_stops_at_an_element_boundary_and_keeps_its_siblings_available() {
    let mut decoder = Decoder::new(b"<?meta info?> <a xmlns='urn:field'>left<skip>middle</skip><!-- note -->right</a><b>\t 27 </b>");
    let a = decoder.first_start().unwrap();
    assert_eq!(a.name, name("urn:field", "a"));
    decoder
        .unmarshal_interface(|decoder| {
            assert_eq!(decoder.decode_string()?, "leftright");
            assert_eq!(decoder.token(), Err(XmlErr::Eof));
            Ok(())
        })
        .unwrap();
    assert_eq!(decoder.first_start().unwrap().name, name("", "b"));
    assert_eq!(decoder.decode_uint64().unwrap(), 27);
    assert_eq!(decoder.token(), Err(XmlErr::Eof));
}
