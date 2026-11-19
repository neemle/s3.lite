//! The select request as a restore request carries it (`<SelectParameters>`): decoded by serde instead of the token
//! stream of the SelectObjectContent request, validated by the same rules.
use crate::support::run_parsed;
use s3lite_s3select::internal::s3select::{as_select_error, SelectRequest, SubS3Select};

/// The request, or the reason it was refused: the text of the decoder, or `code: message` of a select error.
fn parse(xml: &str) -> Result<SelectRequest, String> {
    let sub: SubS3Select = quick_xml::de::from_str(xml).map_err(|error| error.to_string())?;
    SelectRequest::from_sub(sub).map_err(|error| match as_select_error(&error) {
        Some((code, message, _)) => format!("{code}: {message}"),
        None => error.to_string(),
    })
}

fn parameters(expression: &str, input: &str, output: &str, extra: &str) -> String {
    format!(
        "<SelectParameters><Expression>{expression}</Expression><ExpressionType>SQL</ExpressionType>\
         <InputSerialization>{input}</InputSerialization><OutputSerialization>{output}</OutputSerialization>{extra}</SelectParameters>"
    )
}

fn refused(xml: &str) -> String {
    match parse(xml) {
        Ok(_) => panic!("{xml} is accepted"),
        Err(reason) => reason,
    }
}

const ALL: &str = "select * from s3object";

/// Whether `text` holds `fragment`; the text is shown when it does not.
fn contains(text: String, fragment: &str) -> bool {
    let found = text.contains(fragment);
    if !found {
        eprintln!("{text:?} does not hold {fragment:?}");
    }
    found
}

#[tokio::test]
async fn every_option_of_csv_input_and_json_output_is_read() {
    let input = "<CompressionType>NONE</CompressionType><CSV><FileHeaderInfo>USE</FileHeaderInfo><RecordDelimiter>;</RecordDelimiter>\
                 <FieldDelimiter>,</FieldDelimiter><QuoteCharacter>\"</QuoteCharacter><QuoteEscapeCharacter>\"</QuoteEscapeCharacter>\
                 <Comments>#</Comments><AllowQuotedRecordDelimiter>true</AllowQuotedRecordDelimiter></CSV>";
    let output = "<JSON><RecordDelimiter>|</RecordDelimiter></JSON>";
    let request = parse(&parameters("select s.name from s3object s where s.id &gt; 1", input, output, "")).unwrap();
    assert_eq!(request.expression, "select s.name from s3object s where s.id > 1");
    assert_eq!(request.expression_type, "sql");
    let outcome = run_parsed(b"id,name;#comment;1,a;2,b;3,c;", &request).await;
    assert_eq!(outcome.records, "{\"name\":\"b\"}|{\"name\":\"c\"}|");
    assert_eq!(outcome.stream_error, None);
}

#[tokio::test]
async fn every_option_of_csv_output_is_read() {
    let output = "<CSV><QuoteFields>ALWAYS</QuoteFields><RecordDelimiter>!</RecordDelimiter><FieldDelimiter>;</FieldDelimiter>\
                  <QuoteCharacter>'</QuoteCharacter><QuoteEscapeCharacter>\\</QuoteEscapeCharacter></CSV>";
    let request = parse(&parameters(ALL, "<CSV/>", output, "")).unwrap();
    let outcome = run_parsed(b"a,b\nc,d\n", &request).await;
    assert_eq!(outcome.records, "'a';'b'!'c';'d'!");
}

#[tokio::test]
async fn json_input_in_both_layouts_and_compressed_input_run() {
    let lines = parse(&parameters("select s.v from s3object s", "<JSON><Type>LINES</Type></JSON>", "<CSV/>", "")).unwrap();
    assert_eq!(run_parsed(b"{\"v\":1}\n{\"v\":2}\n", &lines).await.records, "1\n2\n");
    let document = parse(&parameters("select s.v from s3object s", "<JSON><Type>DOCUMENT</Type></JSON>", "<CSV/>", "")).unwrap();
    assert_eq!(run_parsed(b"{\"v\":1} {\"v\":2}", &document).await.records, "1\n2\n");
    let gzip = parse(&parameters(ALL, "<CompressionType>GZIP</CompressionType><CSV/>", "<CSV/>", "")).unwrap();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut encoder, b"x,y\n").unwrap();
    assert_eq!(run_parsed(&encoder.finish().unwrap(), &gzip).await.records, "x,y\n");
}

#[tokio::test]
async fn progress_can_be_requested() {
    let request = parse(&parameters(ALL, "<CSV/>", "<CSV/>", "<RequestProgress><Enabled>true</Enabled></RequestProgress>")).unwrap();
    let outcome = run_parsed(b"a\n", &request).await;
    assert_eq!(outcome.records, "a\n");
    assert!(outcome.stats.is_some());
}

#[tokio::test]
async fn the_scan_range_selects_part_of_the_object() {
    let object = b"ab\ncd\nef\n";
    let range = |range: &str| parse(&parameters(ALL, "<CSV/>", "<CSV/>", &format!("<ScanRange>{range}</ScanRange>"))).unwrap();
    assert_eq!(run_parsed(object, &range("<Start>3</Start><End>5</End>")).await.records, "cd\n");
    assert_eq!(run_parsed(object, &range("<Start>6</Start>")).await.records, "ef\n");
    assert_eq!(run_parsed(object, &range("<End>3</End>")).await.records, "ef\n");
}

#[tokio::test]
async fn a_scan_range_that_does_not_fit_the_object_is_refused_when_it_is_opened() {
    let object = b"ab\ncd\nef\n";
    let beyond = run_parsed(object, &parse(&parameters(ALL, "<CSV/>", "<CSV/>", "<ScanRange><Start>100</Start></ScanRange>")).unwrap()).await;
    assert!(beyond.request_error.unwrap().1.contains("seek past end of object"));
    let negative_start = "<ScanRange><Start>18446744073709551615</Start></ScanRange>";
    let outcome = run_parsed(object, &parse(&parameters(ALL, "<CSV/>", "<CSV/>", negative_start)).unwrap()).await;
    assert_eq!(outcome.request_error.unwrap().1, "ScanRange: Start after EOF");
    let long_suffix = "<ScanRange><End>18446744073709551615</End></ScanRange>";
    let outcome = run_parsed(object, &parse(&parameters(ALL, "<CSV/>", "<CSV/>", long_suffix)).unwrap()).await;
    assert_eq!(outcome.request_error.unwrap().1, "ScanRange: End bigger than file");
}

#[test]
fn an_unusable_scan_range_is_refused_with_the_request_error() {
    for range in ["", "<Start>5</Start><End>2</End>"] {
        let reason = refused(&parameters(ALL, "<CSV/>", "<CSV/>", &format!("<ScanRange>{range}</ScanRange>")));
        assert!(reason.starts_with("InvalidRequestParameter: The value of a parameter in ScanRange element is invalid"), "{reason}");
    }
}

#[test]
fn invalid_csv_input_options_are_refused() {
    let refuse = |csv: &str| refused(&parameters(ALL, &format!("<CSV>{csv}</CSV>"), "<CSV/>", ""));
    assert!(contains(refuse("<FileHeaderInfo>bogus</FileHeaderInfo>"), "unsupported FileHeaderInfo"));
    assert!(contains(refuse("<QuoteCharacter>ab</QuoteCharacter>"), "unsupported QuoteCharacter 'ab'"));
    assert!(contains(refuse("<QuoteEscapeCharacter>ab</QuoteEscapeCharacter>"), "unsupported QuoteEscapeCharacter 'ab'"));
    assert!(contains(refuse("<AllowQuotedRecordDelimiter>maybe</AllowQuotedRecordDelimiter>"), "invalid syntax"));
    assert!(contains(refuse("<Bogus>1</Bogus>"), "unknown field"));
}

#[test]
fn json_and_parquet_input_options_are_checked() {
    let refuse = |input: &str| refused(&parameters(ALL, input, "<CSV/>", ""));
    assert!(contains(refuse("<JSON><Type>BOGUS</Type></JSON>"), "The JsonType is invalid"));
    assert!(contains(refuse("<JSON/>"), "The JsonType is invalid"));
    assert!(contains(refuse("<CompressionType>RAR</CompressionType><CSV/>"), "supported compression format"));
    assert!(contains(refuse("<CompressionType>GZIP</CompressionType><Parquet/>"), "The value of a parameter in SelectRequest element is invalid"));
    assert!(contains(refuse("<CSV/><JSON><Type>LINES</Type></JSON>"), "Invalid data source type"));
    assert!(contains(refuse(""), "Invalid data source type"));
    assert!(parse(&parameters(ALL, "<Parquet><Ignored>1</Ignored></Parquet>", "<CSV/>", "")).is_ok());
}

#[test]
fn invalid_output_options_are_refused() {
    let refuse = |output: &str| refused(&parameters(ALL, "<CSV/>", output, ""));
    assert!(contains(refuse("<CSV><QuoteCharacter>ab</QuoteCharacter></CSV>"), "unsupported QuoteCharacter 'ab'"));
    assert!(contains(refuse("<CSV><QuoteEscapeCharacter>ab</QuoteEscapeCharacter></CSV>"), "unsupported QuoteCharacter 'ab'"));
    assert!(contains(refuse("<CSV><Bogus>1</Bogus></CSV>"), "unknown field"));
    assert!(contains(refuse("<JSON><RecordDelimiter>abc</RecordDelimiter></JSON>"), "invalid RecordDelimiter 'abc'"));
    assert!(contains(refuse("<CSV/><JSON><Type>LINES</Type></JSON>"), "more than one format"));
    assert!(contains(refuse(""), "more than one format"));
}

#[test]
fn the_request_itself_is_validated() {
    let reason = refused("<SelectParameters><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><OutputSerialization><CSV/></OutputSerialization></SelectParameters>");
    assert!(reason.starts_with("MissingRequiredParameter: "), "{reason}");
    let reason = refused("<SelectParameters><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization></SelectParameters>");
    assert!(reason.starts_with("MissingRequiredParameter: "), "{reason}");
    let reason = refused(&parameters(ALL, "<CSV/>", "<CSV/>", "").replace("<ExpressionType>SQL", "<ExpressionType>XPath"));
    assert!(reason.starts_with("InvalidExpressionType: "), "{reason}");
    let reason = refused(&parameters("select from", "<CSV/>", "<CSV/>", ""));
    assert!(reason.starts_with("ParseSelectFailure: "), "{reason}");
}

#[tokio::test]
async fn a_parquet_request_needs_the_server_switch() {
    let request = parse(&parameters(ALL, "<Parquet/>", "<CSV/>", "")).unwrap();
    let outcome = run_parsed(b"PAR1", &request).await;
    assert_eq!(outcome.request_error.unwrap().1, "parquet format parsing not enabled on server");
}
