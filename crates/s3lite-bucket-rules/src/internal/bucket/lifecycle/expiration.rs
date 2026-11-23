//! PORT OF go-src/internal/bucket/lifecycle/expiration.go (211 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::internal::bucket::lifecycle::lifecycle::{err_xml_not_well_formed, is_zero_time, zero_time};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc, Timelike};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub(crate) fn err_lifecycle_invalid_date() -> anyhow::Error {
    errorf("Date must be provided in ISO 8601 format".to_string())
}
pub(crate) fn err_lifecycle_invalid_days() -> anyhow::Error {
    errorf("Days must be positive integer when used with Expiration".to_string())
}
pub(crate) fn err_lifecycle_invalid_expiration() -> anyhow::Error {
    errorf("Exactly one of Days (positive integer) or Date (positive ISO 8601 format) should be present inside Expiration.".to_string())
}
pub(crate) fn err_lifecycle_invalid_delete_marker() -> anyhow::Error {
    errorf("Delete marker cannot be specified with Days or Date in a Lifecycle Expiration Policy".to_string())
}
pub(crate) fn err_lifecycle_date_not_midnight() -> anyhow::Error {
    errorf("'Date' must be at midnight GMT".to_string())
}
pub(crate) fn err_lifecycle_invalid_delete_all() -> anyhow::Error {
    errorf("Days (positive integer) should be present inside Expiration with ExpiredObjectAllVersions.".to_string())
}

/// ExpirationDays is a type alias to unmarshal Days in Expiration
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpirationDays(pub isize);

impl XmlUnmarshaler for ExpirationDays {
    /// UnmarshalXML parses number of days from Expiration and validates if
    /// greater than zero
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        let mut num_days: isize = 0;
        decoder.decode_element(&mut num_days, start_element)?;
        if num_days <= 0 {
            return Err(err_lifecycle_invalid_days());
        }
        *self = ExpirationDays(num_days);
        Ok(())
    }
}

impl XmlMarshaler for ExpirationDays {
    /// MarshalXML encodes the number of days; the caller leaves the element out when it is zero.
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) {
        encoder.encode_element(&self.0, start_element)
    }
}

/// ExpirationDate is a embedded type containing time.Time to unmarshal
/// Date in Expiration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ExpirationDate {
    #[serde(rename = "Time")]
    pub time: Timestamp,
}

impl Default for ExpirationDate {
    fn default() -> Self {
        ExpirationDate { time: zero_time() }
    }
}

impl ExpirationDate {
    /// time.Time.IsZero (promoted)
    pub fn is_zero(&self) -> bool {
        is_zero_time(&self.time)
    }
}

impl XmlUnmarshaler for ExpirationDate {
    /// UnmarshalXML parses date from Expiration and validates date format
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start_element: &XmlStartElement) -> Result<()> {
        let date_str = decoder.element_text();
        // While AWS documentation mentions that the date specified
        // must be present in ISO 8601 format, in reality they allow
        // users to provide RFC 3339 compliant dates.
        let Ok(exp_date) = DateTime::parse_from_rfc3339(&date_str) else {
            return Err(err_lifecycle_invalid_date());
        };
        // Allow only date timestamp specifying midnight GMT
        let (hr, minute, sec) = (exp_date.hour(), exp_date.minute(), exp_date.second());
        let nsec = exp_date.nanosecond();
        // loc.String() != time.UTC.String(): only the literal "Z" zone is UTC in Go
        let is_utc = date_str.ends_with('Z') || date_str.ends_with('z');
        if hr != 0 || minute != 0 || sec != 0 || nsec != 0 || !is_utc {
            return Err(err_lifecycle_date_not_midnight());
        }

        *self = ExpirationDate { time: Timestamp(exp_date.with_timezone(&Utc)) };
        Ok(())
    }
}

impl XmlMarshaler for ExpirationDate {
    /// MarshalXML encodes expiration date if it is non-zero and encodes
    /// empty string otherwise
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) {
        if self.is_zero() {
            return;
        }
        encoder.encode_element(&self.time.format("%Y-%m-%dT%H:%M:%SZ").to_string(), start_element)
    }
}

/// ExpireDeleteMarker represents value of ExpiredObjectDeleteMarker field in Expiration XML element.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ExpireDeleteMarker {
    #[serde(rename = "Boolean")]
    pub boolean: Boolean, // embedded
}

// embedded-field promotion (e.DeleteMarker.set / .val)
impl std::ops::Deref for ExpireDeleteMarker {
    type Target = Boolean;
    fn deref(&self) -> &Boolean {
        &self.boolean
    }
}

impl XmlMarshaler for ExpireDeleteMarker {
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) {
        self.boolean.marshal_xml(encoder, start_element)
    }
}

impl XmlUnmarshaler for ExpireDeleteMarker {
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        self.boolean.unmarshal_xml(decoder, start_element)
    }
}

/// Boolean signifies a boolean XML struct with custom marshaling
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Boolean {
    pub val: bool,
    pub set: bool,
    #[serde(rename = "Unused")]
    pub unused: (), // Needed for GOB compatibility
}

/// Expiration - expiration actions for a rule in lifecycle configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Expiration {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName,                // `xml:"Expiration"`
    #[serde(rename = "Days")]
    pub days: ExpirationDays,             // `xml:"Days,omitempty"`
    #[serde(rename = "Date")]
    pub(crate) date: ExpirationDate,             // `xml:"Date,omitempty"`
    #[serde(rename = "DeleteMarker")]
    pub(crate) delete_marker: ExpireDeleteMarker, // `xml:"ExpiredObjectDeleteMarker"`
    // Indicates whether s3.lite will remove all versions. If set to true, all versions will be deleted;
    // if set to false the policy takes no action. This action uses the Days/Date to expire objects.
    // This check is verified for latest version of the object.
    #[serde(rename = "DeleteAll")]
    pub delete_all: Boolean, // `xml:"ExpiredObjectAllVersions"`

    pub set: bool,
}

impl XmlMarshaler for Boolean {
    /// MarshalXML encodes delete marker boolean into an XML form.
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) {
        if !self.set {
            return;
        }
        encoder.encode_element(&self.val, start_element)
    }
}

impl XmlUnmarshaler for Boolean {
    /// UnmarshalXML decodes delete marker boolean from the XML form.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        let mut exp = false;
        decoder.decode_element(&mut exp, start_element)?;
        self.val = exp;
        self.set = true;
        Ok(())
    }
}

impl XmlMarshaler for Expiration {
    /// MarshalXML encodes expiration field into an XML form.
    fn marshal_xml(&self, enc: &mut XmlEncoder, start_element: XmlStartElement) {
        if !self.set {
            return;
        }
        // type expirationWrapper Expiration ; enc.EncodeElement(expirationWrapper(e), startElement)
        enc.encode_start(&start_element);
        if self.days.0 != 0 {
            enc.encode_element(&self.days, xml_start("Days"));
        }
        enc.encode_element(&self.date, xml_start("Date"));
        enc.encode_element(&self.delete_marker, xml_start("ExpiredObjectDeleteMarker"));
        enc.encode_element(&self.delete_all, xml_start("ExpiredObjectAllVersions"));
        enc.encode_end(&start_element.name)
    }
}

impl XmlUnmarshaler for Expiration {
    /// UnmarshalXML decodes expiration field from the XML form.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        // type expirationWrapper Expiration ; var exp expirationWrapper
        let mut exp = Expiration::default();
        exp.xml_name = start_element.name.clone();
        while let Some(se) = decoder.next_start() {
            match se.name.local.as_str() {
                "Days" => decoder.decode_element(&mut exp.days, &se)?,
                "Date" => decoder.decode_element(&mut exp.date, &se)?,
                "ExpiredObjectDeleteMarker" => decoder.decode_element(&mut exp.delete_marker, &se)?,
                "ExpiredObjectAllVersions" => decoder.decode_element(&mut exp.delete_all, &se)?,
                _ => decoder.skip(),
            }
        }
        *self = exp;
        self.set = true;
        Ok(())
    }
}

impl Expiration {
    /// Validate - validates the "Expiration" element
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }

        // DeleteMarker cannot be specified if date or dates are specified.
        if (!self.is_days_null() || !self.is_date_null()) && self.delete_marker.set {
            return Err(err_lifecycle_invalid_delete_marker());
        }

        if !self.delete_marker.set && !self.delete_all.set && self.is_days_null() && self.is_date_null() {
            return Err(err_xml_not_well_formed());
        }

        // Both expiration days and date are specified
        if !self.is_days_null() && !self.is_date_null() {
            return Err(err_lifecycle_invalid_expiration());
        }

        // DeleteAll set without expiration days
        if self.delete_all.set && self.is_days_null() {
            return Err(err_lifecycle_invalid_delete_all());
        }

        Ok(())
    }

    /// IsDaysNull returns true if days field is null
    pub(crate) fn is_days_null(&self) -> bool {
        self.days == ExpirationDays(0)
    }

    /// IsDateNull returns true if date field is null
    pub(crate) fn is_date_null(&self) -> bool {
        self.date.is_zero()
    }

    /// IsNull returns true if both date and days fields are null
    pub fn is_null(&self) -> bool {
        self.is_days_null() && self.is_date_null()
    }
}
