//! The select request decoded through the Go encoding/xml token stream (internal::s3select::xmldecode): `S3Select.UnmarshalXML`,
//! `InputSerialization.UnmarshalXML`, `OutputSerialization.UnmarshalXML` and `CompressionType.UnmarshalXML` of
//! internal/s3select/select.go, each step as the reflection based decoder takes it (repeated elements overwrite, unknown
//! elements are skipped, number and entity errors read like Go's). DOS-83.
use super::super::*;
use anyhow::{anyhow, Result};
use crate::internal::s3select::xmldecode::{Decoder, Name, StartElement};
use super::*;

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
        "InputSerialization" => decoder.unmarshal_interface(|decoder| out.input.unmarshal_tok(decoder))?,
        "OutputSerialization" => decoder.unmarshal_interface(|decoder| out.output.unmarshal_tok(decoder))?,
        "RequestProgress" => decoder.decode_struct(|decoder, se| progress_field(decoder, se, &mut out.progress))?,
        "ScanRange" => {
            let sr = out.scan_range.get_or_insert_with(ScanRange::default);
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
fn scan_range_field(decoder: &mut Decoder, se: &StartElement, out: &mut ScanRange) -> Result<bool> {
    match se.name.local.as_str() {
        "Start" => out.start = Some(decoder.decode_uint64()?),
        "End" => out.end = Some(decoder.decode_uint64()?),
        _ => return Ok(false),
    }
    Ok(true)
}

impl CompressionType {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshal_tok(&mut self, decoder: &mut Decoder) -> Result<()> {
        let text = match decoder.decode_string() {
            Ok(text) => text,
            Err(error) => return Err(err_malformed_xml(Some(error)).into()),
        };
        *self = CompressionType::from_string(&text)?;
        Ok(())
    }
}

impl InputSerialization {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshal_tok(&mut self, decoder: &mut Decoder) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsed_input = SubInputSerialization::default();
        if let Err(error) = decoder.decode_struct(|decoder, se| input_field(decoder, se, &mut parsed_input)) {
            return Err(err_malformed_xml(Some(error)).into());
        }
        self.from_sub(parsed_input)
    }
}

fn input_field(decoder: &mut Decoder, se: &StartElement, out: &mut SubInputSerialization) -> Result<bool> {
    match se.name.local.as_str() {
        "CompressionType" => decoder.unmarshal_interface(|decoder| out.compression_type.unmarshal_tok(decoder))?,
        "CSV" => decoder.unmarshal_interface(|decoder| out.csv_args.unmarshal_xml(decoder, se))?,
        "JSON" => decoder.unmarshal_interface(|decoder| out.json_args.unmarshal_xml(decoder, se))?,
        "Parquet" => decoder.unmarshal_interface(|decoder| out.parquet_args.unmarshal_xml(decoder, se))?,
        _ => return Ok(false),
    }
    Ok(true)
}

impl OutputSerialization {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshal_tok(&mut self, decoder: &mut Decoder) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsed_output = SubOutputSerialization::default();
        if let Err(error) = decoder.decode_struct(|decoder, se| output_field(decoder, se, &mut parsed_output)) {
            return Err(err_malformed_xml(Some(error)).into());
        }
        self.from_sub(parsed_output)
    }
}

fn output_field(decoder: &mut Decoder, se: &StartElement, out: &mut SubOutputSerialization) -> Result<bool> {
    match se.name.local.as_str() {
        "CSV" => decoder.unmarshal_interface(|decoder| out.csv_args.unmarshal_xml(decoder, se))?,
        "JSON" => decoder.unmarshal_interface(|decoder| out.json_args.unmarshal_xml(decoder, se))?,
        _ => return Ok(false),
    }
    Ok(true)
}
