//! PORT OF go-src/internal/bucket/lifecycle/expiration.go (211 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc, Timelike};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub fn errLifecycleInvalidDate() -> anyhow::Error {
    Errorf("Date must be provided in ISO 8601 format".to_string())
}
pub fn errLifecycleInvalidDays() -> anyhow::Error {
    Errorf("Days must be positive integer when used with Expiration".to_string())
}
pub fn errLifecycleInvalidExpiration() -> anyhow::Error {
    Errorf("Exactly one of Days (positive integer) or Date (positive ISO 8601 format) should be present inside Expiration.".to_string())
}
pub fn errLifecycleInvalidDeleteMarker() -> anyhow::Error {
    Errorf("Delete marker cannot be specified with Days or Date in a Lifecycle Expiration Policy".to_string())
}
pub fn errLifecycleDateNotMidnight() -> anyhow::Error {
    Errorf("'Date' must be at midnight GMT".to_string())
}
pub fn errLifecycleInvalidDeleteAll() -> anyhow::Error {
    Errorf("Days (positive integer) should be present inside Expiration with ExpiredObjectAllVersions.".to_string())
}

/// ExpirationDays is a type alias to unmarshal Days in Expiration
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpirationDays(pub isize);

impl xml_Unmarshaler for ExpirationDays {
    /// UnmarshalXML parses number of days from Expiration and validates if
    /// greater than zero
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        let mut numDays: isize = 0;
        d.DecodeElement(&mut numDays, startElement)?;
        if numDays <= 0 {
            return Err(errLifecycleInvalidDays());
        }
        *self = ExpirationDays(numDays);
        Ok(())
    }
}

impl xml_Marshaler for ExpirationDays {
    /// MarshalXML encodes number of days to expire if it is non-zero and
    /// encodes empty string otherwise
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        if self.0 == 0 {
            return Ok(());
        }
        e.EncodeElement(&self.0, startElement)
    }
}

/// ExpirationDate is a embedded type containing time.Time to unmarshal
/// Date in Expiration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpirationDate {
    pub Time: crate::domain::kernel::gotime::Time,
}

impl Default for ExpirationDate {
    fn default() -> Self {
        ExpirationDate { Time: zeroTime() }
    }
}

impl ExpirationDate {
    /// time.Time.IsZero (promoted)
    pub fn IsZero(&self) -> bool {
        isZeroTime(&self.Time)
    }
}

impl xml_Unmarshaler for ExpirationDate {
    /// UnmarshalXML parses date from Expiration and validates date format
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        let mut dateStr = String::new();
        d.DecodeElement(&mut dateStr, startElement)?;
        // While AWS documentation mentions that the date specified
        // must be present in ISO 8601 format, in reality they allow
        // users to provide RFC 3339 compliant dates.
        let expDate = match DateTime::parse_from_rfc3339(&dateStr) {
            Ok(t) => t,
            Err(_) => return Err(errLifecycleInvalidDate()),
        };
        // Allow only date timestamp specifying midnight GMT
        let (hr, m, sec) = (expDate.hour(), expDate.minute(), expDate.second());
        let nsec = expDate.nanosecond();
        // loc.String() != time.UTC.String(): only the literal "Z" zone is UTC in Go
        let isUTC = dateStr.ends_with('Z') || dateStr.ends_with('z');
        if hr != 0 || m != 0 || sec != 0 || nsec != 0 || !isUTC {
            return Err(errLifecycleDateNotMidnight());
        }

        *self = ExpirationDate { Time: crate::domain::kernel::gotime::Time(expDate.with_timezone(&Utc)) };
        Ok(())
    }
}

impl xml_Marshaler for ExpirationDate {
    /// MarshalXML encodes expiration date if it is non-zero and encodes
    /// empty string otherwise
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        if self.IsZero() {
            return Ok(());
        }
        e.EncodeElement(&self.Time.format("%Y-%m-%dT%H:%M:%SZ").to_string(), startElement)
    }
}

/// ExpireDeleteMarker represents value of ExpiredObjectDeleteMarker field in Expiration XML element.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExpireDeleteMarker {
    pub Boolean: Boolean, // embedded
}

// embedded-field promotion (e.DeleteMarker.set / .val)
impl std::ops::Deref for ExpireDeleteMarker {
    type Target = Boolean;
    fn deref(&self) -> &Boolean {
        &self.Boolean
    }
}
impl std::ops::DerefMut for ExpireDeleteMarker {
    fn deref_mut(&mut self) -> &mut Boolean {
        &mut self.Boolean
    }
}

impl xml_Marshaler for ExpireDeleteMarker {
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        self.Boolean.MarshalXML(e, startElement)
    }
}

impl xml_Unmarshaler for ExpireDeleteMarker {
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        self.Boolean.UnmarshalXML(d, startElement)
    }
}

/// Boolean signifies a boolean XML struct with custom marshaling
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Boolean {
    pub val: bool,
    pub set: bool,
    pub Unused: (), // Needed for GOB compatibility
}

/// Expiration - expiration actions for a rule in lifecycle configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Expiration {
    pub XMLName: xml_Name,                // `xml:"Expiration"`
    pub Days: ExpirationDays,             // `xml:"Days,omitempty"`
    pub Date: ExpirationDate,             // `xml:"Date,omitempty"`
    pub DeleteMarker: ExpireDeleteMarker, // `xml:"ExpiredObjectDeleteMarker"`
    // Indicates whether s3.lite will remove all versions. If set to true, all versions will be deleted;
    // if set to false the policy takes no action. This action uses the Days/Date to expire objects.
    // This check is verified for latest version of the object.
    pub DeleteAll: Boolean, // `xml:"ExpiredObjectAllVersions"`

    pub set: bool,
}

impl xml_Marshaler for Boolean {
    /// MarshalXML encodes delete marker boolean into an XML form.
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        e.EncodeElement(&self.val, startElement)
    }
}

impl xml_Unmarshaler for Boolean {
    /// UnmarshalXML decodes delete marker boolean from the XML form.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        let mut exp = false;
        d.DecodeElement(&mut exp, startElement)?;
        self.val = exp;
        self.set = true;
        Ok(())
    }
}

impl xml_Marshaler for Expiration {
    /// MarshalXML encodes expiration field into an XML form.
    fn MarshalXML(&self, enc: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        // type expirationWrapper Expiration ; enc.EncodeElement(expirationWrapper(e), startElement)
        enc.EncodeStart(&startElement)?;
        if self.Days.0 != 0 {
            enc.EncodeElement(&self.Days, xml_Start("Days"))?;
        }
        enc.EncodeElement(&self.Date, xml_Start("Date"))?;
        enc.EncodeElement(&self.DeleteMarker, xml_Start("ExpiredObjectDeleteMarker"))?;
        enc.EncodeElement(&self.DeleteAll, xml_Start("ExpiredObjectAllVersions"))?;
        enc.EncodeEnd(&startElement.Name)
    }
}

impl xml_Unmarshaler for Expiration {
    /// UnmarshalXML decodes expiration field from the XML form.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        // type expirationWrapper Expiration ; var exp expirationWrapper
        let mut exp = Expiration::default();
        exp.XMLName = startElement.Name.clone();
        while let Some(se) = d.NextStart()? {
            match se.Name.Local.as_str() {
                "Days" => d.DecodeElement(&mut exp.Days, &se)?,
                "Date" => d.DecodeElement(&mut exp.Date, &se)?,
                "ExpiredObjectDeleteMarker" => d.DecodeElement(&mut exp.DeleteMarker, &se)?,
                "ExpiredObjectAllVersions" => d.DecodeElement(&mut exp.DeleteAll, &se)?,
                _ => d.Skip()?,
            }
        }
        *self = exp;
        self.set = true;
        Ok(())
    }
}

impl Expiration {
    /// Validate - validates the "Expiration" element
    pub fn Validate(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }

        // DeleteMarker cannot be specified if date or dates are specified.
        if (!self.IsDaysNull() || !self.IsDateNull()) && self.DeleteMarker.set {
            return Err(errLifecycleInvalidDeleteMarker());
        }

        if !self.DeleteMarker.set && !self.DeleteAll.set && self.IsDaysNull() && self.IsDateNull() {
            return Err(errXMLNotWellFormed());
        }

        // Both expiration days and date are specified
        if !self.IsDaysNull() && !self.IsDateNull() {
            return Err(errLifecycleInvalidExpiration());
        }

        // DeleteAll set without expiration days
        if self.DeleteAll.set && self.IsDaysNull() {
            return Err(errLifecycleInvalidDeleteAll());
        }

        Ok(())
    }

    /// IsDaysNull returns true if days field is null
    pub fn IsDaysNull(&self) -> bool {
        self.Days == ExpirationDays(0)
    }

    /// IsDateNull returns true if date field is null
    pub fn IsDateNull(&self) -> bool {
        self.Date.IsZero()
    }

    /// IsNull returns true if both date and days fields are null
    pub fn IsNull(&self) -> bool {
        self.IsDaysNull() && self.IsDateNull()
    }
}
