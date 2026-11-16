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
pub(super) fn decodeRequest(data: &[u8]) -> Result<subS3Select> {
    let mut d = Decoder::new(data);
    let start = d.FirstStart()?;
    let mut sub = subS3Select::default();
    d.UnmarshalInterface(|d| unmarshalSelect(d, start, &mut sub))?;
    Ok(sub)
}

// S3Select.UnmarshalXML: the legacy root name is accepted; whatever the typed decode reports is MalformedXML unless it is
// already an s3Error
fn unmarshalSelect(d: &mut Decoder, mut start: StartElement, out: &mut subS3Select) -> Result<()> {
    if start.Name.Local == legacyXMLName {
        start.Name = Name { Space: String::new(), Local: "SelectRequest".to_string() };
    }
    match decodeSelectElement(d, &start, out) {
        Err(err) if s3lite_errkit::find::<_, s3Error>(&err).is_none() => Err(errMalformedXML(Some(err)).into()),
        r => r,
    }
}

// d.DecodeElement(&parsedS3Select, &start): the XMLName field names the expected root element
fn decodeSelectElement(d: &mut Decoder, start: &StartElement, out: &mut subS3Select) -> Result<()> {
    if start.Name.Local != "SelectRequest" {
        return Err(anyhow!("expected element type <SelectRequest> but have <{}>", start.Name.Local));
    }
    d.DecodeStruct(|d, se| selectField(d, se, out))
}

fn selectField(d: &mut Decoder, se: &StartElement, out: &mut subS3Select) -> Result<bool> {
    match se.Name.Local.as_str() {
        "Expression" => out.Expression = d.DecodeString()?,
        "ExpressionType" => out.ExpressionType = d.DecodeString()?,
        "InputSerialization" => d.UnmarshalInterface(|d| out.Input.unmarshalTok(d))?,
        "OutputSerialization" => d.UnmarshalInterface(|d| out.Output.unmarshalTok(d))?,
        "RequestProgress" => d.DecodeStruct(|d, se| progressField(d, se, &mut out.Progress))?,
        "ScanRange" => {
            let sr = out.ScanRange.get_or_insert_with(ScanRange::default);
            d.DecodeStruct(|d, se| scanRangeField(d, se, sr))?
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn progressField(d: &mut Decoder, se: &StartElement, out: &mut RequestProgress) -> Result<bool> {
    if se.Name.Local != "Enabled" {
        return Ok(false);
    }
    out.Enabled = d.DecodeBool()?;
    Ok(true)
}

// Start and End are *uint64: a repeated element overwrites the value the first one allocated
fn scanRangeField(d: &mut Decoder, se: &StartElement, out: &mut ScanRange) -> Result<bool> {
    match se.Name.Local.as_str() {
        "Start" => out.Start = Some(d.DecodeUint64()?),
        "End" => out.End = Some(d.DecodeUint64()?),
        _ => return Ok(false),
    }
    Ok(true)
}

impl CompressionType {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshalTok(&mut self, d: &mut Decoder) -> Result<()> {
        let s = match d.DecodeString() {
            Ok(s) => s,
            Err(err) => return Err(errMalformedXML(Some(err)).into()),
        };
        *self = CompressionType::fromString(&s)?;
        Ok(())
    }
}

impl InputSerialization {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshalTok(&mut self, d: &mut Decoder) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsedInput = subInputSerialization::default();
        if let Err(err) = d.DecodeStruct(|d, se| inputField(d, se, &mut parsedInput)) {
            return Err(errMalformedXML(Some(err)).into());
        }
        self.fromSub(parsedInput)
    }
}

fn inputField(d: &mut Decoder, se: &StartElement, out: &mut subInputSerialization) -> Result<bool> {
    match se.Name.Local.as_str() {
        "CompressionType" => d.UnmarshalInterface(|d| out.CompressionType.unmarshalTok(d))?,
        "CSV" => d.UnmarshalInterface(|d| out.CSVArgs.UnmarshalXML(d, se))?,
        "JSON" => d.UnmarshalInterface(|d| out.JSONArgs.UnmarshalXML(d, se))?,
        "Parquet" => d.UnmarshalInterface(|d| out.ParquetArgs.UnmarshalXML(d, se))?,
        _ => return Ok(false),
    }
    Ok(true)
}

impl OutputSerialization {
    /// UnmarshalXML - decodes XML data (token stream version).
    pub(super) fn unmarshalTok(&mut self, d: &mut Decoder) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        let mut parsedOutput = subOutputSerialization::default();
        if let Err(err) = d.DecodeStruct(|d, se| outputField(d, se, &mut parsedOutput)) {
            return Err(errMalformedXML(Some(err)).into());
        }
        self.fromSub(parsedOutput)
    }
}

fn outputField(d: &mut Decoder, se: &StartElement, out: &mut subOutputSerialization) -> Result<bool> {
    match se.Name.Local.as_str() {
        "CSV" => d.UnmarshalInterface(|d| out.CSVArgs.UnmarshalXML(d, se))?,
        "JSON" => d.UnmarshalInterface(|d| out.JSONArgs.UnmarshalXML(d, se))?,
        _ => return Ok(false),
    }
    Ok(true)
}
