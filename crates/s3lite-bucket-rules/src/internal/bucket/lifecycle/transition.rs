//! PORT OF go-src/internal/bucket/lifecycle/transition.go (178 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_start,
};
use crate::internal::bucket::lifecycle::lifecycle::{
    ObjectOpts, err_xml_not_well_formed, expected_expiry_time, is_zero_time, zero_time,
};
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

pub(crate) fn err_transition_invalid_days() -> anyhow::Error {
    errorf("Days must be 0 or greater when used with Transition".to_string())
}
pub(crate) fn err_transition_invalid_date() -> anyhow::Error {
    errorf("Date must be provided in ISO 8601 format".to_string())
}
pub(crate) fn err_transition_invalid() -> anyhow::Error {
    errorf("Exactly one of Days (0 or greater) or Date (positive ISO 8601 format) should be present in Transition.".to_string())
}
pub(crate) fn err_transition_date_not_midnight() -> anyhow::Error {
    errorf("'Date' must be at midnight GMT".to_string())
}

/// TransitionDate is a embedded type containing time.Time to unmarshal
/// Date in Transition
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct TransitionDate {
    #[serde(rename = "Time")]
    pub time: Timestamp,
}

impl Default for TransitionDate {
    fn default() -> Self {
        TransitionDate { time: zero_time() }
    }
}

impl TransitionDate {
    /// time.Time.IsZero (promoted)
    pub fn is_zero(&self) -> bool {
        is_zero_time(&self.time)
    }
}

impl XmlUnmarshaler for TransitionDate {
    /// UnmarshalXML parses date from Transition and validates date format
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start_element: &XmlStartElement) -> Result<()> {
        let date_str = decoder.element_text();
        // While AWS documentation mentions that the date specified
        // must be present in ISO 8601 format, in reality they allow
        // users to provide RFC 3339 compliant dates.
        let Ok(trn_date) = DateTime::parse_from_rfc3339(&date_str) else {
            return Err(err_transition_invalid_date());
        };
        // Allow only date timestamp specifying midnight GMT
        let (hr, minute, sec) = (trn_date.hour(), trn_date.minute(), trn_date.second());
        let nsec = trn_date.nanosecond();
        // loc.String() != time.UTC.String(): only the literal "Z" zone is UTC in Go
        let is_utc = date_str.ends_with('Z') || date_str.ends_with('z');
        if hr != 0 || minute != 0 || sec != 0 || nsec != 0 || !is_utc {
            return Err(err_transition_date_not_midnight());
        }

        *self = TransitionDate { time: Timestamp(trn_date.with_timezone(&Utc)) };
        Ok(())
    }
}

impl XmlMarshaler for TransitionDate {
    /// MarshalXML encodes expiration date if it is non-zero and encodes
    /// empty string otherwise
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) {
        if self.is_zero() {
            return;
        }
        encoder.encode_element(&self.time.format("%Y-%m-%dT%H:%M:%SZ").to_string(), start_element)
    }
}

/// TransitionDays is a type alias to unmarshal Days in Transition
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionDays(pub isize);

impl XmlUnmarshaler for TransitionDays {
    /// UnmarshalXML parses number of days from Transition and validates if
    /// >= 0
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        let mut days: isize = 0;
        decoder.decode_element(&mut days, start_element)?;

        if days < 0 {
            return Err(err_transition_invalid_days());
        }
        *self = TransitionDays(days);

        Ok(())
    }
}

impl XmlMarshaler for TransitionDays {
    /// MarshalXML encodes number of days to expire if it is non-zero and
    /// encodes empty string otherwise
    fn marshal_xml(&self, encoder: &mut XmlEncoder, start_element: XmlStartElement) {
        encoder.encode_element(&self.0, start_element)
    }
}

/// Transition - transition actions for a rule in lifecycle configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Transition {
    #[serde(rename = "XMLName")]
    pub xml_name: XmlName,      // `xml:"Transition"`
    #[serde(rename = "Days")]
    pub days: TransitionDays,   // `xml:"Days,omitempty"`
    #[serde(rename = "Date")]
    pub(crate) date: TransitionDate,   // `xml:"Date,omitempty"`
    #[serde(rename = "StorageClass")]
    pub storage_class: String,   // `xml:"StorageClass,omitempty"`

    pub set: bool,
}


impl XmlMarshaler for Transition {
    /// MarshalXML encodes transition field into an XML form.
    fn marshal_xml(&self, enc: &mut XmlEncoder, start: XmlStartElement) {
        if !self.set {
            return;
        }
        // type transitionWrapper Transition ; enc.EncodeElement(transitionWrapper(t), start)
        enc.encode_start(&start);
        if self.days.0 != 0 {
            enc.encode_element(&self.days, xml_start("Days"));
        }
        enc.encode_element(&self.date, xml_start("Date"));
        if self.storage_class != "" {
            enc.encode_element(&self.storage_class, xml_start("StorageClass"));
        }
        enc.encode_end(&start.name)
    }
}

impl XmlUnmarshaler for Transition {
    /// UnmarshalXML decodes transition field from the XML form.
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start_element: &XmlStartElement) -> Result<()> {
        // type transitionWrapper Transition ; var trw transitionWrapper
        let mut trw = Transition::default();
        trw.xml_name = start_element.name.clone();
        while let Some(se) = decoder.next_start() {
            match se.name.local.as_str() {
                "Days" => decoder.decode_element(&mut trw.days, &se)?,
                "Date" => decoder.decode_element(&mut trw.date, &se)?,
                "StorageClass" => trw.storage_class = decoder.element_text(),
                _ => decoder.skip(),
            }
        }
        *self = trw;
        self.set = true;
        Ok(())
    }
}

impl Transition {
    /// Validate - validates the "Transition" element
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.set {
            return Ok(());
        }

        if !self.is_date_null() && self.days.0 > 0 {
            return Err(err_transition_invalid());
        }

        if self.storage_class == "" {
            return Err(err_xml_not_well_formed());
        }
        Ok(())
    }

    /// IsDateNull returns true if date field is null
    pub(crate) fn is_date_null(&self) -> bool {
        self.date.is_zero()
    }

    /// IsNull returns true if both date and days fields are null
    pub fn is_null(&self) -> bool {
        self.storage_class == ""
    }

    /// NextDue returns the upcoming transition date for the latest version `object`, or `None` when the rule has no
    /// transition; zero days mean immediate tiering, i.e the object is eligible since its creation.
    pub(crate) fn next_due(&self, object: &ObjectOpts) -> Option<Timestamp> {
        if self.is_null() {
            return None;
        }
        if !self.is_date_null() {
            return Some(self.date.time);
        }
        Some(expected_expiry_time(object.mod_time, self.days.0))
    }
}
