//! PORT OF go-src/internal/bucket/lifecycle/transition.go (178 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use chrono::{DateTime, Utc, Timelike};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub fn errTransitionInvalidDays() -> anyhow::Error {
    Errorf("Days must be 0 or greater when used with Transition".to_string())
}
pub fn errTransitionInvalidDate() -> anyhow::Error {
    Errorf("Date must be provided in ISO 8601 format".to_string())
}
pub fn errTransitionInvalid() -> anyhow::Error {
    Errorf("Exactly one of Days (0 or greater) or Date (positive ISO 8601 format) should be present in Transition.".to_string())
}
pub fn errTransitionDateNotMidnight() -> anyhow::Error {
    Errorf("'Date' must be at midnight GMT".to_string())
}

/// TransitionDate is a embedded type containing time.Time to unmarshal
/// Date in Transition
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransitionDate {
    pub Time: crate::domain::kernel::gotime::Time,
}

impl Default for TransitionDate {
    fn default() -> Self {
        TransitionDate { Time: zeroTime() }
    }
}

impl TransitionDate {
    /// time.Time.IsZero (promoted)
    pub fn IsZero(&self) -> bool {
        isZeroTime(&self.Time)
    }
}

impl xml_Unmarshaler for TransitionDate {
    /// UnmarshalXML parses date from Transition and validates date format
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        let mut dateStr = String::new();
        d.DecodeElement(&mut dateStr, startElement)?;
        // While AWS documentation mentions that the date specified
        // must be present in ISO 8601 format, in reality they allow
        // users to provide RFC 3339 compliant dates.
        let trnDate = match DateTime::parse_from_rfc3339(&dateStr) {
            Ok(t) => t,
            Err(_) => return Err(errTransitionInvalidDate()),
        };
        // Allow only date timestamp specifying midnight GMT
        let (hr, m, sec) = (trnDate.hour(), trnDate.minute(), trnDate.second());
        let nsec = trnDate.nanosecond();
        // loc.String() != time.UTC.String(): only the literal "Z" zone is UTC in Go
        let isUTC = dateStr.ends_with('Z') || dateStr.ends_with('z');
        if hr != 0 || m != 0 || sec != 0 || nsec != 0 || !isUTC {
            return Err(errTransitionDateNotMidnight());
        }

        *self = TransitionDate { Time: crate::domain::kernel::gotime::Time(trnDate.with_timezone(&Utc)) };
        Ok(())
    }
}

impl xml_Marshaler for TransitionDate {
    /// MarshalXML encodes expiration date if it is non-zero and encodes
    /// empty string otherwise
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        if self.IsZero() {
            return Ok(());
        }
        e.EncodeElement(&self.Time.format("%Y-%m-%dT%H:%M:%SZ").to_string(), startElement)
    }
}

/// TransitionDays is a type alias to unmarshal Days in Transition
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionDays(pub isize);

impl xml_Unmarshaler for TransitionDays {
    /// UnmarshalXML parses number of days from Transition and validates if
    /// >= 0
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        let mut days: isize = 0;
        d.DecodeElement(&mut days, startElement)?;

        if days < 0 {
            return Err(errTransitionInvalidDays());
        }
        *self = TransitionDays(days);

        Ok(())
    }
}

impl xml_Marshaler for TransitionDays {
    /// MarshalXML encodes number of days to expire if it is non-zero and
    /// encodes empty string otherwise
    fn MarshalXML(&self, e: &mut xml_Encoder, startElement: xml_StartElement) -> Result<()> {
        e.EncodeElement(&self.0, startElement)
    }
}

/// Transition - transition actions for a rule in lifecycle configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Transition {
    pub XMLName: xml_Name,      // `xml:"Transition"`
    pub Days: TransitionDays,   // `xml:"Days,omitempty"`
    pub Date: TransitionDate,   // `xml:"Date,omitempty"`
    pub StorageClass: String,   // `xml:"StorageClass,omitempty"`

    pub set: bool,
}

impl Transition {
    /// IsEnabled returns if transition is enabled.
    pub fn IsEnabled(&self) -> bool {
        self.set
    }
}

impl xml_Marshaler for Transition {
    /// MarshalXML encodes transition field into an XML form.
    fn MarshalXML(&self, enc: &mut xml_Encoder, start: xml_StartElement) -> Result<()> {
        if !self.set {
            return Ok(());
        }
        // type transitionWrapper Transition ; enc.EncodeElement(transitionWrapper(t), start)
        enc.EncodeStart(&start)?;
        if self.Days.0 != 0 {
            enc.EncodeElement(&self.Days, xml_Start("Days"))?;
        }
        enc.EncodeElement(&self.Date, xml_Start("Date"))?;
        if self.StorageClass != "" {
            enc.EncodeElement(&self.StorageClass, xml_Start("StorageClass"))?;
        }
        enc.EncodeEnd(&start.Name)
    }
}

impl xml_Unmarshaler for Transition {
    /// UnmarshalXML decodes transition field from the XML form.
    fn UnmarshalXML(&mut self, d: &mut xml_Decoder, startElement: &xml_StartElement) -> Result<()> {
        // type transitionWrapper Transition ; var trw transitionWrapper
        let mut trw = Transition::default();
        trw.XMLName = startElement.Name.clone();
        while let Some(se) = d.NextStart()? {
            match se.Name.Local.as_str() {
                "Days" => d.DecodeElement(&mut trw.Days, &se)?,
                "Date" => d.DecodeElement(&mut trw.Date, &se)?,
                "StorageClass" => d.DecodeElement(&mut trw.StorageClass, &se)?,
                _ => d.Skip()?,
            }
        }
        *self = trw;
        self.set = true;
        Ok(())
    }
}

impl Transition {
    /// Validate - validates the "Transition" element
    pub fn Validate(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }

        if !self.IsDateNull() && self.Days.0 > 0 {
            return Err(errTransitionInvalid());
        }

        if self.StorageClass == "" {
            return Err(errXMLNotWellFormed());
        }
        Ok(())
    }

    /// IsDateNull returns true if date field is null
    pub fn IsDateNull(&self) -> bool {
        self.Date.IsZero()
    }

    /// IsNull returns true if both date and days fields are null
    pub fn IsNull(&self) -> bool {
        self.StorageClass == ""
    }

    /// NextDue returns upcoming transition date for obj and true if applicable,
    /// returns false otherwise.
    pub fn NextDue(&self, obj: &ObjectOpts) -> (crate::domain::kernel::gotime::Time, bool) {
        if !obj.IsLatest || self.IsNull() {
            return (zeroTime(), false);
        }

        if !self.IsDateNull() {
            return (self.Date.Time, true);
        }

        // Days == 0 indicates immediate tiering, i.e object is eligible for tiering since its creation.
        if self.Days.0 == 0 {
            return (obj.ModTime, true);
        }
        (ExpectedExpiryTime(obj.ModTime, self.Days.0), true)
    }
}
