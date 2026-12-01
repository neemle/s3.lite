use crate::internal::bucket::object::lock::lock::lock_object::is_empty_status;
use anyhow::anyhow;
use crate::prelude::Result;
use quick_xml::events::Event;
use serde::{Deserialize, Serialize};
use crate::internal::bucket::object::lock::lock::lock_object::{check_legal_hold_root, next_start_element};
use crate::internal::bucket::object::lock::lock::LegalHoldStatus;

/// ObjectLegalHold specified in
/// https://docs.aws.amazon.com/AmazonS3/latest/API/API_PutObjectLegalHold.html
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "LegalHold")]
pub struct ObjectLegalHold {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    #[serde(rename = "Status", default, skip_serializing_if = "is_empty_status")]
    pub status: LegalHoldStatus,
}

impl ObjectLegalHold {
/// UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, xml_str: &str) -> Result<()> {
        let mut reader = quick_xml::Reader::from_str(xml_str);
        let Some(root) = next_start_element(&mut reader)? else {
            return Ok(());
        };
        check_legal_hold_root(root.local_name().as_ref())?;
        let mut root_closed = false;
        loop {
            match reader.read_event()? {
                Event::Start(element) => {
                    self.decode_child(&mut reader, &element, element.local_name().as_ref())?;
                }
                Event::End(_) => root_closed = true,
                Event::Eof if root_closed => return Ok(()),
                Event::Eof => return Err(anyhow!("XML syntax error: unexpected EOF")),
                _ => {}
            }
        }
    }

/// Decodes the child element `se` (named `name`) of the legal hold.
    fn decode_child(
        &mut self,
        reader: &mut quick_xml::Reader<&[u8]>,
        se: &quick_xml::events::BytesStart,
        name: &str,
    ) -> Result<()> {
        if name != "Status" {
            return Err(anyhow!("expected element type <Status> but have <{}>", name));
        }
        let state = reader.read_text(se.name())?;
        self.status = LegalHoldStatus(state.to_string());
        Ok(())
    }

/// IsEmpty returns true if struct is empty
    pub fn is_blank(&self) -> bool {
        !self.status.valid()
    }
}

#[cfg(test)]
#[path = "legal_hold_document_tests.rs"]
mod legal_hold_document_tests;
