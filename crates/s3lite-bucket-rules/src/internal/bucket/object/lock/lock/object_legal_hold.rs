use crate::internal::bucket::object::lock::lock::ntp_clock::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::LazyLock;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::ntp_clock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::lock_object::{check_legal_hold_root, next_start_element};
use crate::internal::bucket::object::lock::lock::legal_hold_status::LegalHoldStatus;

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
        // TODO(port): streaming xml.Decoder token loop; emulated with quick_xml Reader
        let mut reader = quick_xml::Reader::from_str(xml_str);
        let mut first = true;
        while let Some(se) = next_start_element(&mut reader)? {
            let name = se.local_name().as_ref().to_string();
            if std::mem::take(&mut first) {
                check_legal_hold_root(&name)?;
                continue;
            }
            self.decode_child(&mut reader, &se, &name)?;
        }
        Ok(())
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
