use anyhow::anyhow;
use crate::prelude::Result;
use serde::Deserialize;
use crate::internal::s3select::xmldecode::{Decoder, Token, XmlErr};

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

pub(super) const DEFAULT_RECORD_DELIMITER: &str = "\n";

pub(super) const DEFAULT_FIELD_DELIMITER: char = ',';

pub(super) const DEFAULT_QUOTE_CHARACTER: char = '"';

pub(super) const DEFAULT_COMMENT_CHARACTER: char = '#';

/// What an empty QuoteCharacter of the output means: no quote character at all.
pub(super) const NO_QUOTE_CHARACTER: char = '\0';
