//! PORT OF go-src/internal/s3select/parquet/args.go (43 lines)
#![warn(unused_must_use)]
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

// ReaderArgs - represents elements inside <InputSerialization><Parquet/> in request XML.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ReaderArgs {
    pub unmarshaled: bool,
}

// <Parquet/> carries no options: whatever is inside the element is ignored and its presence marks the args as unmarshaled
impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer)?;
        Ok(ReaderArgs { unmarshaled: true })
    }
}

impl ReaderArgs {
    // IsEmpty - returns whether reader args is empty or not.
    pub fn is_blank(&self) -> bool {
        !self.unmarshaled
    }

    // UnmarshalXML - decodes XML data.
    pub fn unmarshal_xml(&mut self, decoder: &mut crate::internal::s3select::xmldecode::Decoder, _start: &crate::internal::s3select::xmldecode::StartElement) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML(): a struct without fields, every child element is skipped.
        decoder.decode_struct(|_, _| Ok(false))?;

        self.unmarshaled = true;
        Ok(())
    }
}
