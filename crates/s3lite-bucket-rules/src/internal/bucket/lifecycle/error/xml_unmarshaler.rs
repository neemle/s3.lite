use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::lifecycle::error::xml_start_element::XmlStartElement;
use crate::internal::bucket::lifecycle::error::xml_decoder::XmlDecoder;

/// encoding/xml.Unmarshaler (and, for plain types, the reflection based decoding)
pub trait XmlUnmarshaler {
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, start: &XmlStartElement) -> Result<()>;
}

impl XmlUnmarshaler for i64 {
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start: &XmlStartElement) -> Result<()> {
        let text = decoder.chardata();
        if text.len() == 0 {
            *self = 0;
            return Ok(());
        }
        *self = text.trim().parse::<i64>()?;
        Ok(())
    }
}

impl XmlUnmarshaler for isize {
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start: &XmlStartElement) -> Result<()> {
        let text = decoder.chardata();
        if text.len() == 0 {
            *self = 0;
            return Ok(());
        }
        *self = text.trim().parse::<isize>()?;
        Ok(())
    }
}

impl XmlUnmarshaler for bool {
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start: &XmlStartElement) -> Result<()> {
        let text = decoder.chardata();
        if text.len() == 0 {
            *self = false;
            return Ok(());
        }
        // strconv.ParseBool
        *self = match text.trim() {
            "1" | "t" | "T" | "true" | "TRUE" | "True" => true,
            "0" | "f" | "F" | "false" | "FALSE" | "False" => false,
            other => return Err(anyhow::anyhow!("strconv.ParseBool: parsing {:?}: invalid syntax", other)),
        };
        Ok(())
    }
}

impl XmlUnmarshaler for Timestamp {
    fn unmarshal_xml(&mut self, decoder: &mut XmlDecoder, _start: &XmlStartElement) -> Result<()> {
        let text = decoder.chardata();
        *self = Timestamp(chrono::DateTime::parse_from_rfc3339(text.trim())?.with_timezone(&chrono::Utc));
        Ok(())
    }
}
