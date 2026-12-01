use super::request_xml::decode_request;
use super::{CompressionType, InputFormat, OutputFormat, ScanRange, SelectRequest};
use crate::internal::s3select::{as_select_error, csv, json};

#[test]
fn the_legacy_request_name_decodes_the_known_fields_and_skips_extensions() {
    let xml = br#"
        <SelectObjectContentRequest>
            <Extension/>
            <Expression>SELECT * FROM S3Object</Expression><ExpressionType>SqL</ExpressionType>
            <InputSerialization>
                <Extension>ignored</Extension><CompressionType>sNaPpY</CompressionType>
                <CSV>
                    <FileHeaderInfo>IGNORE</FileHeaderInfo><RecordDelimiter>;</RecordDelimiter>
                    <FileHeaderInfo/>
                    <FieldDelimiter>|</FieldDelimiter><QuoteCharacter>'</QuoteCharacter>
                    <QuoteEscapeCharacter>!</QuoteEscapeCharacter><Comments>#</Comments>
                    <AllowQuotedRecordDelimiter/>
                </CSV>
            </InputSerialization>
            <OutputSerialization>
                <Extension/><JSON><Extension/><RecordDelimiter>||</RecordDelimiter></JSON>
            </OutputSerialization>
            <RequestProgress><Extension/><Enabled> True </Enabled></RequestProgress>
            <ScanRange><Extension/><Start/><Start> 4 </Start><End>8</End></ScanRange>
        </SelectObjectContentRequest>"#;
    let request = SelectRequest::from_sub(decode_request(xml).unwrap()).unwrap();
    assert_eq!(request.expression, "SELECT * FROM S3Object");
    assert_eq!(request.expression_type, "sql");
    assert!(request.progress.enabled);
    assert_eq!(request.scan_range, Some(ScanRange::Between { start: 4, end: 8 }));
    assert_eq!(request.input.compression_type, CompressionType::Snappy);
    let InputFormat::Csv(args) = request.input.format else {
        panic!("CSV input expected")
    };
    assert_eq!(args.file_header_info, csv::FileHeaderInfo::Ignore);
    assert_eq!(
        (
            args.record_delimiter.as_str(),
            args.field_delimiter,
            args.quote_character,
            args.quote_escape_character,
            args.comment_character
        ),
        (";", '|', Some('\''), '!', '#'),
    );
    let OutputFormat::Json(args) = request.output.format else {
        panic!("JSON output expected")
    };
    assert_eq!(args.record_delimiter, "||");
}

#[test]
fn the_token_decoder_keeps_the_final_format_arguments_for_each_side() {
    let xml = br#"
        <SelectRequest>
            <InputSerialization><CompressionType/><JSON><Extension/><Type>Document</Type><Type>LiNeS</Type></JSON></InputSerialization>
            <OutputSerialization><CSV><QuoteFields>aLwAyS</QuoteFields><FieldDelimiter/><RecordDelimiter>|</RecordDelimiter>
                <QuoteCharacter/><QuoteEscapeCharacter>!</QuoteEscapeCharacter></CSV></OutputSerialization>
        </SelectRequest>"#;
    let decoded = decode_request(xml).unwrap();
    let input = decoded.input.unwrap();
    assert_eq!(input.compression_type, CompressionType::None);
    let InputFormat::Json(args) = input.format else {
        panic!("JSON input expected")
    };
    assert_eq!(args.content_type, json::JsonType::Lines);
    let OutputFormat::Csv(args) = decoded.output.unwrap().format else {
        panic!("CSV output expected")
    };
    assert!(args.always_quote);
    assert_eq!(args.field_delimiter, None);
    assert_eq!(args.record_delimiter, "|");
    assert_eq!(args.quote_character, '\0');
    assert_eq!(args.quote_escape_character, '!');

    let xml = b"<SelectRequest><InputSerialization><Parquet><Extension><Nested/></Extension></Parquet></InputSerialization><OutputSerialization><JSON/></OutputSerialization></SelectRequest>";
    let decoded = decode_request(xml).unwrap();
    assert!(matches!(decoded.input.unwrap().format, InputFormat::Parquet(_)));
    let OutputFormat::Json(args) = decoded.output.unwrap().format else {
        panic!("JSON output expected")
    };
    assert_eq!(args.record_delimiter, "\n");
}

#[test]
fn token_decoder_distinguishes_invalid_xml_from_conflicting_formats() {
    for (body, code, message) in [
        (
            "<Unrelated/>",
            "MalformedXML",
            "expected element type <SelectRequest> but have <Unrelated>",
        ),
        ("<SelectRequest>", "MalformedXML", "unexpected EOF"),
        ("<SelectRequest><Extension>", "MalformedXML", "unexpected EOF"),
        (
            "<SelectRequest><RequestProgress><Enabled>maybe</Enabled></RequestProgress></SelectRequest>",
            "MalformedXML",
            "invalid syntax",
        ),
        ("<SelectRequest><RequestProgress><Enabled>", "MalformedXML", "unexpected EOF"),
        (
            "<SelectRequest><Expression><Skip></Expression>",
            "MalformedXML",
            "element <Skip> closed by </Expression>",
        ),
        ("<SelectRequest><ExpressionType>", "MalformedXML", "unexpected EOF"),
        (
            "<SelectRequest><ScanRange><Start>-3</Start></ScanRange></SelectRequest>",
            "MalformedXML",
            "strconv.ParseUint",
        ),
        (
            "<SelectRequest><ScanRange><End>18446744073709551616</End></ScanRange></SelectRequest>",
            "MalformedXML",
            "value out of range",
        ),
        ("<SelectRequest><ScanRange><Start>", "MalformedXML", "unexpected EOF"),
        ("<SelectRequest><InputSerialization><CSV>", "MalformedXML", "unexpected EOF"),
        (
            "<SelectRequest><InputSerialization><CSV><AllowQuotedRecordDelimiter>",
            "MalformedXML",
            "unexpected EOF",
        ),
        (
            "<SelectRequest><InputSerialization><CSV><FieldDelimiter>",
            "MalformedXML",
            "unexpected EOF",
        ),
        (
            "<SelectRequest><InputSerialization><CSV><QuoteCharacter>ab</QuoteCharacter></CSV></InputSerialization></SelectRequest>",
            "MalformedXML",
            "unsupported QuoteCharacter 'ab'",
        ),
        (
            "<SelectRequest><InputSerialization><CSV><Unknown/></CSV></InputSerialization></SelectRequest>",
            "MalformedXML",
            "unrecognized option",
        ),
        (
            "<SelectRequest><OutputSerialization><CSV><Unknown/></CSV></OutputSerialization></SelectRequest>",
            "MalformedXML",
            "unrecognized option",
        ),
        (
            "<SelectRequest><OutputSerialization><CSV><QuoteCharacter>ab</QuoteCharacter></CSV></OutputSerialization></SelectRequest>",
            "MalformedXML",
            "unsupported QuoteCharacter 'ab'",
        ),
        (
            "<SelectRequest><OutputSerialization><CSV><QuoteEscapeCharacter>ab</QuoteEscapeCharacter></CSV></OutputSerialization></SelectRequest>",
            "MalformedXML",
            "unsupported QuoteCharacter 'ab'",
        ),
        ("<SelectRequest><InputSerialization><JSON><Type>", "MalformedXML", "unexpected EOF"),
        (
            "<SelectRequest><OutputSerialization><JSON><RecordDelimiter>",
            "MalformedXML",
            "unexpected EOF",
        ),
        (
            "<SelectRequest><OutputSerialization><JSON><RecordDelimiter>long</RecordDelimiter></JSON></OutputSerialization></SelectRequest>",
            "MalformedXML",
            "invalid RecordDelimiter 'long'",
        ),
        (
            "<SelectRequest><InputSerialization><CompressionType>ZIP</CompressionType><CSV/></InputSerialization></SelectRequest>",
            "MalformedXML",
            "supported compression format",
        ),
        (
            "<SelectRequest><InputSerialization><CompressionType>&unknown;</CompressionType></InputSerialization></SelectRequest>",
            "MalformedXML",
            "invalid character entity",
        ),
        (
            "<SelectRequest><InputSerialization><JSON><Type>ARRAY</Type></JSON></InputSerialization></SelectRequest>",
            "MalformedXML",
            "JsonType",
        ),
        (
            "<SelectRequest><InputSerialization><CSV/><JSON><Type>LINES</Type></JSON></InputSerialization></SelectRequest>",
            "InvalidDataSource",
            "Invalid data source type",
        ),
        (
            "<SelectRequest><InputSerialization><CompressionType>GZIP</CompressionType><Parquet/></InputSerialization></SelectRequest>",
            "InvalidRequestParameter",
            "SelectRequest element is invalid",
        ),
        (
            "<SelectRequest><OutputSerialization><JSON/><CSV/></OutputSerialization></SelectRequest>",
            "ObjectSerializationConflict",
            "more than one format",
        ),
    ] {
        let error = decode_request(body.as_bytes()).err().expect("invalid request accepted");
        let (actual_code, actual_message, _) = as_select_error(&error).expect("typed S3 error");
        assert_eq!(actual_code, code, "{body}: {error:#}");
        assert!(actual_message.contains(message), "{body}: {actual_message:?}");
    }
}

#[test]
fn initial_token_errors_are_returned_before_request_validation() {
    let error = decode_request(b"<?xml version='1.1'?><SelectRequest/>").err().unwrap();
    assert_eq!(error.to_string(), "xml: unsupported version \"1.1\"; only version 1.0 is supported");
}

#[test]
fn semantic_validation_reports_the_expression_type_and_sql_syntax_separately() {
    for (expression_type, expression, expected_code) in [
        ("XPath", "/object", "InvalidExpressionType"),
        ("SQL", "SELECT FROM", "ParseSelectFailure"),
    ] {
        let xml = format!(
            "<SelectRequest><ExpressionType>{expression_type}</ExpressionType><Expression>{expression}</Expression>\
             <InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectRequest>",
        );
        let error = SelectRequest::from_sub(decode_request(xml.as_bytes()).unwrap()).err().unwrap();
        assert_eq!(as_select_error(&error).unwrap().0, expected_code);
    }
}

#[test]
fn missing_and_reversed_scan_endpoints_return_the_scan_range_error() {
    for range in ["<ScanRange/>", "<ScanRange><Start>9</Start><End>8</End></ScanRange>"] {
        let decoded = decode_request(format!("<SelectRequest>{range}</SelectRequest>").as_bytes()).unwrap();
        let error = SelectRequest::from_sub(decoded).err().expect("invalid range accepted");
        let (code, detail, _) = as_select_error(&error).unwrap();
        assert_eq!(code, "InvalidRequestParameter");
        assert!(detail.contains("ScanRange element"), "{detail}");
    }
}
