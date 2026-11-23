//! PORT OF go-src/internal/s3select/parquet/args.go (43 lines)
#![warn(unused_must_use)]
use crate::prelude::Result;
use serde::Deserialize;
use base64::Engine as _;

use crate::internal::s3select::xmldecode::Decoder;

// Copyright (c) 2015-2021 MinIO, Inc. (AGPLv3, see go-src)

// ReaderArgs - represents elements inside <InputSerialization><Parquet/> in request XML: the element has no options,
// whatever is inside of it is ignored and its presence names the format.
#[derive(Debug, Clone)]
pub(crate) struct ReaderArgs;

impl<'de> Deserialize<'de> for ReaderArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        serde::de::IgnoredAny::deserialize(deserializer).map(|_| ReaderArgs)
    }
}

impl ReaderArgs {
    // UnmarshalXML - decodes the element from the token stream: a struct without fields, every child element is skipped.
    pub(crate) fn from_tokens(decoder: &mut Decoder) -> Result<ReaderArgs> {
        decoder.decode_struct(|_, _| Ok(false)).map(|()| ReaderArgs)
    }
}
