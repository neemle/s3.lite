use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use quick_xml::events::Event;
use quick_xml::Reader;
use std::io::{BufReader, Read};

// Copyright (c) 2015-2025 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// Package cors implements the S3 per-bucket CORS configuration type,
// its validation, and origin/method/header matching helpers.

/// maxCORSRules is the maximum number of rules allowed per bucket (AWS S3 limit).
pub(crate) const MAX_CORS_RULES: usize = 100;

/// maxCORSRuleIDLen is the maximum length of a CORSRule <ID> (AWS S3 limit).
pub(crate) const MAX_CORS_RULE_ID_LEN: usize = 255;

/// maxCORSMaxAgeSeconds is the largest value representable by the int32
/// MaxAgeSeconds shape used by the S3 API model.
pub(crate) const MAX_CORS_MAX_AGE_SECONDS: i64 = (1i64 << 31) - 1;

/// Deepest element nesting accepted in a CORS document. A valid document is three levels deep
/// (CORSConfiguration, CORSRule, AllowedOrigin); the bound keeps a hostile body from exhausting the stack.
pub(super) const MAX_XML_DEPTH: usize = 16;
