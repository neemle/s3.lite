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
    let mut d = Decoder::new(data);
    let start = d.first_start()?;
    let mut sub = SubS3Select::default();
    d.unmarshal_interface(|d| unmarshal_select(d, start, &mut sub))?;
    Ok(sub)
}

// S3Select.UnmarshalXML: the legacy root name is accepted; whatever the typed decode reports is MalformedXML unless it is
// already an s3Error
fn unmarshal_select(d: &mut Decoder, mut start: StartElement, out: &mut SubS3Select) -> Result<()> {
    if start.name.local == LEGACY_XML_NAME {
        start.name = Name { space: String::new(), local: "SelectRequest".to_string() };
    }
    match decode_select_element(d, &start, out) {
        Err(err) if s3lite_errkit::find::<_, S3Error>(&err).is_none() => Err(err_malformed_xml(Some(err)).into()),
        r => r,
    }
}

// d.DecodeElement(&parsedS3Select, &start): the XMLName field names the expected root element
fn decode_select_element(d: &mut Decoder, start: &StartElement, out: &mut SubS3Select) -> Result<()> {
    if start.name.local != "SelectRequest" {
        return Err(anyhow!("expected element type <SelectRequest> but have <{}>", start.name.local));
    }
    d.decode_struct(|d, se| select_field(d, se, out))
}

fn select_field(d: &mut Decoder, se: &StartElement, out: &mut SubS3Select) -> Result<bool> {
    match se.name.local.as_str() {
        "Expression" => out.expression = d.decode_string()?,
        "ExpressionType" => out.expression_type = d.decode_string()?,
        "InputSerialization" => d.unmarshal_interface(|d| out.input.unmarshal_tok(d))?,
        "OutputSerialization" => d.unmarshal_interface(|d| out.output.unmarshal_tok(d))?,
        "RequestProgress" => d.decode_struct(|d, se| progress_field(d, se, &mut out.progress))?,
        "ScanRange" => {
            let sr = out.scan_range.get_or_insert_with(ScanRange::default);
            d.decode_struct(|d, se| scan_range_field(d, se, sr))?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn progress_field(d: &mut Decoder, se: &StartElement, out: &mut RequestProgress) -> Result<bool> {
    if se.name.local != "Enabled" {
        return Ok(false);
    }
    out.enabled = d.decode_bool()?;
    Ok(true)
}

// Start and End are *uint64: a repeated element overwrites the value the first one allocated
fn scan_range_field(d: &mut Decoder, se: &StartElement, out: &mut ScanRange) -> Result<bool> {
    match se.name.local.as_str() {
        "Start" => out.start = Some(d.decode_uint64()?),
        "End" => out.end = Some(d.decode_uint64()?),
        _ => return Ok(false),
    }
    Ok(true)
}

impl CompressionType {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshal_tok(&mut self, d: &mut Decoder) -> Result<()> {
        let s = match d.decode_string() {
            Ok(s) => s,
            Err(err) => return Err(err_malformed_xml(Some(err)).into()),
        };
        *self = CompressionType::from_string(&s)?;
        Ok(())
    }
}

impl InputSerialization {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshal_tok(&mut self, d: &mut Decoder) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsed_input = SubInputSerialization::default();
        if let Err(err) = d.decode_struct(|d, se| input_field(d, se, &mut parsed_input)) {
            return Err(err_malformed_xml(Some(err)).into());
        }
        self.from_sub(parsed_input)
    }
}

fn input_field(d: &mut Decoder, se: &StartElement, out: &mut SubInputSerialization) -> Result<bool> {
    match se.name.local.as_str() {
        "CompressionType" => d.unmarshal_interface(|d| out.compression_type.unmarshal_tok(d))?,
        "CSV" => d.unmarshal_interface(|d| out.csv_args.unmarshal_xml(d, se))?,
        "JSON" => d.unmarshal_interface(|d| out.json_args.unmarshal_xml(d, se))?,
        "Parquet" => d.unmarshal_interface(|d| out.parquet_args.unmarshal_xml(d, se))?,
        _ => return Ok(false),
    }
    Ok(true)
}

impl OutputSerialization {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshal_tok(&mut self, d: &mut Decoder) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsed_output = SubOutputSerialization::default();
        if let Err(err) = d.decode_struct(|d, se| output_field(d, se, &mut parsed_output)) {
            return Err(err_malformed_xml(Some(err)).into());
        }
        self.from_sub(parsed_output)
    }
}

fn output_field(d: &mut Decoder, se: &StartElement, out: &mut SubOutputSerialization) -> Result<bool> {
    match se.name.local.as_str() {
        "CSV" => d.unmarshal_interface(|d| out.csv_args.unmarshal_xml(d, se))?,
        "JSON" => d.unmarshal_interface(|d| out.json_args.unmarshal_xml(d, se))?,
        _ => return Ok(false),
    }
    Ok(true)
}
