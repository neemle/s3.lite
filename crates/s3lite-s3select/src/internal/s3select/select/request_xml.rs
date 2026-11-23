//! The select request decoded through the Go encoding/xml token stream (internal::s3select::xmldecode): `S3Select.UnmarshalXML`,
//! `InputSerialization.UnmarshalXML`, `OutputSerialization.UnmarshalXML` and `CompressionType.UnmarshalXML` of
//! internal/s3select/select.go, each step as the reflection based decoder takes it (repeated elements overwrite, unknown
//! elements are skipped, number and entity errors read like Go's). DOS-83.
use crate::internal::s3select::errors::{S3Error, err_malformed_xml};
use crate::internal::s3select::select::part_01_record_reader::{
    CompressionType, InputSerialization, OutputSerialization, RequestProgress, ScanRangeArgs,
    SubInputSerialization, SubOutputSerialization,
};
use crate::internal::s3select::select::part_02_scan_range_nilable::{LEGACY_XML_NAME, SubS3Select};
use base64::Engine as _;
use serde::de::Error as _;
use anyhow::{anyhow, Result};
use crate::internal::s3select::xmldecode::{Decoder, Name, StartElement};
use crate::internal::s3select::{csv, json, parquet};

/// decodeRequest is `xml.NewDecoder(r).Decode(&S3Select{})` up to (and including) the checks of S3Select.UnmarshalXML
/// that run before the semantic validation of `fromSub`.
pub(super) fn decode_request(data: &[u8]) -> Result<SubS3Select> {
    let mut decoder = Decoder::new(data);
    let start = decoder.first_start()?;
    let mut sub = SubS3Select::default();
    decoder.unmarshal_interface(|decoder| unmarshal_select(decoder, start, &mut sub))?;
    Ok(sub)
}

// S3Select.UnmarshalXML: the legacy root name is accepted; whatever the typed decode reports is MalformedXML unless it is
// already an s3Error
fn unmarshal_select(decoder: &mut Decoder, mut start: StartElement, out: &mut SubS3Select) -> Result<()> {
    if start.name.local == LEGACY_XML_NAME {
        start.name = Name { space: String::new(), local: "SelectRequest".to_string() };
    }
    match decode_select_element(decoder, &start, out) {
        Err(error) if s3lite_errkit::find::<_, S3Error>(&error).is_none() => Err(err_malformed_xml(Some(error)).into()),
        outcome => outcome,
    }
}

// d.DecodeElement(&parsedS3Select, &start): the XMLName field names the expected root element
fn decode_select_element(decoder: &mut Decoder, start: &StartElement, out: &mut SubS3Select) -> Result<()> {
    if start.name.local != "SelectRequest" {
        return Err(anyhow!("expected element type <SelectRequest> but have <{}>", start.name.local));
    }
    decoder.decode_struct(|decoder, se| select_field(decoder, se, out))
}

fn select_field(decoder: &mut Decoder, se: &StartElement, out: &mut SubS3Select) -> Result<bool> {
    match se.name.local.as_str() {
        "Expression" => out.expression = decoder.decode_string()?,
        "ExpressionType" => out.expression_type = decoder.decode_string()?,
        "InputSerialization" => decoder.unmarshal_interface(|decoder| Ok(out.input = Some(InputSerialization::from_tokens(decoder)?)))?,
        "OutputSerialization" => decoder.unmarshal_interface(|decoder| Ok(out.output = Some(OutputSerialization::from_tokens(decoder)?)))?,
        "RequestProgress" => decoder.decode_struct(|decoder, se| progress_field(decoder, se, &mut out.progress))?,
        "ScanRange" => {
            let sr = out.scan_range.get_or_insert_with(ScanRangeArgs::default);
            decoder.decode_struct(|decoder, se| scan_range_field(decoder, se, sr))?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn progress_field(decoder: &mut Decoder, se: &StartElement, out: &mut RequestProgress) -> Result<bool> {
    if se.name.local != "Enabled" {
        return Ok(false);
    }
    out.enabled = decoder.decode_bool()?;
    Ok(true)
}

// Start and End are *uint64: a repeated element overwrites the value the first one allocated
fn scan_range_field(decoder: &mut Decoder, se: &StartElement, out: &mut ScanRangeArgs) -> Result<bool> {
    match se.name.local.as_str() {
        "Start" => out.start = Some(decoder.decode_uint64()?),
        "End" => out.end = Some(decoder.decode_uint64()?),
        _ => return Ok(false),
    }
    Ok(true)
}

impl CompressionType {
    /// UnmarshalXML - decodes the text of <CompressionType> from the token stream.
    fn from_tokens(decoder: &mut Decoder) -> Result<CompressionType> {
        let text = match decoder.decode_string() {
            Ok(text) => text,
            Err(error) => return Err(err_malformed_xml(Some(error)).into()),
        };
        CompressionType::from_string(&text)
    }
}

impl InputSerialization {
    /// UnmarshalXML - decodes the child elements of <InputSerialization> from the token stream.
    fn from_tokens(decoder: &mut Decoder) -> Result<InputSerialization> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsed_input = SubInputSerialization::default();
        if let Err(error) = decoder.decode_struct(|decoder, start| input_field(decoder, start, &mut parsed_input)) {
            return Err(err_malformed_xml(Some(error)).into());
        }
        parsed_input.into_input()
    }
}

fn input_field(decoder: &mut Decoder, start: &StartElement, out: &mut SubInputSerialization) -> Result<bool> {
    match start.name.local.as_str() {
        "CompressionType" => decoder.unmarshal_interface(|decoder| CompressionType::from_tokens(decoder).map(|value| out.compression_type = Some(value)))?,
        "CSV" => decoder.unmarshal_interface(|decoder| csv::ReaderArgs::from_tokens(decoder).map(|value| out.csv = Some(value)))?,
        "JSON" => decoder.unmarshal_interface(|decoder| json::ReaderArgs::from_tokens(decoder).map(|value| out.json = Some(value)))?,
        "Parquet" => decoder.unmarshal_interface(|decoder| parquet::ReaderArgs::from_tokens(decoder).map(|value| out.parquet = Some(value)))?,
        _ => return Ok(false),
    }
    Ok(true)
}

impl OutputSerialization {
    /// UnmarshalXML - decodes the child elements of <OutputSerialization> from the token stream.
    fn from_tokens(decoder: &mut Decoder) -> Result<OutputSerialization> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsed_output = SubOutputSerialization::default();
        if let Err(error) = decoder.decode_struct(|decoder, start| output_field(decoder, start, &mut parsed_output)) {
            return Err(err_malformed_xml(Some(error)).into());
        }
        parsed_output.into_output()
    }
}

fn output_field(decoder: &mut Decoder, start: &StartElement, out: &mut SubOutputSerialization) -> Result<bool> {
    match start.name.local.as_str() {
        "CSV" => decoder.unmarshal_interface(|decoder| Ok(out.csv = Some(csv::WriterArgs::from_tokens(decoder)?)))?,
        "JSON" => decoder.unmarshal_interface(|decoder| Ok(out.json = Some(json::WriterArgs::from_tokens(decoder)?)))?,
        _ => return Ok(false),
    }
    Ok(true)
}
