use super::{ReaderArgs, WriterArgs};

#[test]
fn restored_output_options_preserve_valid_custom_delimiters_and_quote_characters() {
    let xml = concat!(
        "<CSV><QuoteFields>AlWaYs</QuoteFields><RecordDelimiter>|</RecordDelimiter>",
        "<FieldDelimiter>;</FieldDelimiter><QuoteCharacter>'</QuoteCharacter>",
        "<QuoteEscapeCharacter>!</QuoteEscapeCharacter></CSV>",
    );
    let args: WriterArgs = quick_xml::de::from_str(xml).unwrap();
    assert!(args.always_quote);
    assert_eq!(args.record_delimiter, "|");
    assert_eq!(args.field_delimiter, Some(';'));
    assert_eq!(args.quote_character, '\'');
    assert_eq!(args.quote_escape_character, '!');
}

#[test]
fn malformed_csv_output_elements_keep_their_xml_errors() {
    use crate::internal::s3select::xmldecode::Decoder;

    for xml in [b"<".as_slice(), b"<QuoteCharacter>&unknown;</QuoteCharacter>"] {
        let error = WriterArgs::from_tokens(&mut Decoder::new(xml)).unwrap_err();
        assert!(error.to_string().contains("XML syntax error"), "{error:#}");
    }
}

#[test]
fn restored_boolean_fields_follow_the_xml_boolean_syntax() {
    let error = quick_xml::de::from_str::<ReaderArgs>(
        "<CSV><AllowQuotedRecordDelimiter>yes</AllowQuotedRecordDelimiter></CSV>",
    )
    .unwrap_err();
    assert!(error.to_string().contains("invalid syntax"));
    let args: ReaderArgs =
        quick_xml::de::from_str("<CSV><AllowQuotedRecordDelimiter>True</AllowQuotedRecordDelimiter></CSV>").unwrap();
    assert_eq!(args.field_delimiter, ',');
}
