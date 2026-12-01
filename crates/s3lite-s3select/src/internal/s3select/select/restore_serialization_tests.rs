use super::{CompressionType, InputFormat, InputSerialization, OutputFormat, OutputSerialization};
use crate::internal::s3select::{csv, json};

#[test]
fn restore_input_uses_the_csv_defaults_and_honors_explicit_options() {
    for (header, expected) in [
        ("none", csv::FileHeaderInfo::None),
        ("uSE", csv::FileHeaderInfo::Use),
        ("Ignore", csv::FileHeaderInfo::Ignore),
    ] {
        let xml = format!(
            concat!(
                "<InputSerialization><CompressionType>zstd</CompressionType><CSV><FileHeaderInfo>{}</FileHeaderInfo>",
                "<FieldDelimiter>:</FieldDelimiter><RecordDelimiter>;</RecordDelimiter><QuoteCharacter/><QuoteEscapeCharacter/>",
                "<AllowQuotedRecordDelimiter> True </AllowQuotedRecordDelimiter><Comments>#</Comments></CSV></InputSerialization>",
            ),
            header,
        );
        let input: InputSerialization = quick_xml::de::from_str(&xml).unwrap();
        assert_eq!(input.compression_type, CompressionType::Zstd);
        let InputFormat::Csv(args) = input.format else {
            panic!("CSV input expected")
        };
        assert_eq!(args.file_header_info, expected);
        assert_eq!(args.field_delimiter, ':');
        assert_eq!(args.record_delimiter, ";");
        assert_eq!(args.quote_character, None);
        assert_eq!(args.quote_escape_character, '"');
        assert_eq!(args.comment_character, '#');
    }
    let input: InputSerialization =
        quick_xml::de::from_str("<InputSerialization><CSV><RecordDelimiter/><FieldDelimiter/></CSV></InputSerialization>").unwrap();
    assert_eq!(input.compression_type, CompressionType::None);
    let InputFormat::Csv(args) = input.format else {
        panic!("CSV input expected")
    };
    assert_eq!(args.record_delimiter, "\n");
    assert_eq!(args.field_delimiter, ',');
    assert_eq!(args.quote_character, Some('"'));
}

#[test]
fn restore_json_serialization_separates_the_input_record_type_from_the_output_delimiter() {
    let input: InputSerialization =
        quick_xml::de::from_str("<InputSerialization><JSON><Type>document</Type></JSON></InputSerialization>").unwrap();
    let InputFormat::Json(args) = input.format else {
        panic!("JSON input expected")
    };
    assert_eq!(args.content_type, json::JsonType::Document);
    for (text, delimiter) in [("<JSON/>", "\n"), ("<JSON><RecordDelimiter>·</RecordDelimiter></JSON>", "·")] {
        let xml = format!("<OutputSerialization>{text}</OutputSerialization>");
        let output: OutputSerialization = quick_xml::de::from_str(&xml).unwrap();
        let OutputFormat::Json(args) = output.format else {
            panic!("JSON output expected")
        };
        assert_eq!(args.record_delimiter, delimiter);
    }

    let error = quick_xml::de::from_str::<InputSerialization>("<InputSerialization><JSON/></InputSerialization>")
        .err()
        .unwrap();
    assert!(error.to_string().contains("JsonType"), "{error}");
    let error = quick_xml::de::from_str::<OutputSerialization>(
        "<OutputSerialization><JSON><RecordDelimiter>long</RecordDelimiter></JSON></OutputSerialization>",
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("invalid RecordDelimiter"), "{error}");
}

#[test]
fn restore_parquet_ignores_extension_fields_and_csv_output_defaults_remain_available() {
    let input: InputSerialization =
        quick_xml::de::from_str("<InputSerialization><Parquet><Extension><Nested/></Extension></Parquet></InputSerialization>").unwrap();
    assert!(matches!(input.format, InputFormat::Parquet(_)));
    assert_eq!(input.compression_type, CompressionType::None);

    let output: OutputSerialization = quick_xml::de::from_str("<OutputSerialization><CSV/></OutputSerialization>").unwrap();
    let OutputFormat::Csv(args) = output.format else {
        panic!("CSV output expected")
    };
    assert!(!args.always_quote);
    assert_eq!(args.record_delimiter, "\n");
    assert_eq!(args.field_delimiter, Some(','));
    assert_eq!(args.quote_character, '"');
    assert_eq!(args.quote_escape_character, '"');

    for field in ["QuoteCharacter", "QuoteEscapeCharacter"] {
        let xml = format!("<OutputSerialization><CSV><{field}>ab</{field}></CSV></OutputSerialization>");
        let error = quick_xml::de::from_str::<OutputSerialization>(&xml).err().unwrap();
        assert!(error.to_string().contains("unsupported QuoteCharacter 'ab'"), "{error}");
    }
}

#[test]
fn restore_csv_and_compression_deserializers_preserve_the_parameter_in_the_error() {
    for (field, message) in [
        ("<FileHeaderInfo>maybe</FileHeaderInfo>", "unsupported FileHeaderInfo"),
        ("<QuoteCharacter>两个</QuoteCharacter>", "unsupported QuoteCharacter"),
        (
            "<QuoteEscapeCharacter>ab</QuoteEscapeCharacter>",
            "unsupported QuoteEscapeCharacter",
        ),
        (
            "<AllowQuotedRecordDelimiter>maybe</AllowQuotedRecordDelimiter>",
            "strconv.ParseBool",
        ),
    ] {
        let xml = format!("<InputSerialization><CSV>{field}</CSV></InputSerialization>");
        let error = quick_xml::de::from_str::<InputSerialization>(&xml).err().unwrap();
        assert!(error.to_string().contains(message), "{xml}: {error}");
    }
    let xml = "<InputSerialization><CompressionType>ZIP</CompressionType><CSV/></InputSerialization>";
    let error = quick_xml::de::from_str::<InputSerialization>(xml).err().unwrap();
    assert!(error.to_string().contains("supported compression format"), "{error}");
}
