//! The select request as a restore request carries it (`<SelectParameters>`): decoded by serde instead of the token
//! stream of the SelectObjectContent request, validated by the same rules.
use crate::internal::s3select::{as_select_error, SelectRequest, SubS3Select};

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
