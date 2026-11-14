//! PORT OF go-src/internal/s3select/parquet/args.go (43 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

// ReaderArgs - represents elements inside <InputSerialization><Parquet/> in request XML.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReaderArgs {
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
    pub fn IsEmpty(&self) -> bool {
        !self.unmarshaled
    }

    // UnmarshalXML - decodes XML data.
    // TODO(port): xml.Decoder / xml.StartElement have no direct quick-xml equivalent.
    pub fn UnmarshalXML(&mut self, d: &mut crate::vendor::xml::Decoder, start: &crate::vendor::xml::StartElement) -> Result<()> {
        // Make subtype to avoid recursive UnmarshalXML().
        #[derive(Debug, Clone, Default, Serialize, Deserialize)]
        struct subReaderArgs {
            unmarshaled: bool,
        }
        let mut parsedArgs = subReaderArgs::default();
        d.DecodeElement(&mut parsedArgs, start)?;

        self.unmarshaled = true;
        Ok(())
    }
}
