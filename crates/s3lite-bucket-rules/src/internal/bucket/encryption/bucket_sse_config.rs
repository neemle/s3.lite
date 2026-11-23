//! PORT OF go-src/internal/bucket/encryption/bucket-sse-config.go (171 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use std::io::Read;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

use crate::internal::crypto;
use crate::internal::http as xhttp;

/// AES256 is used with SSE-S3
pub(crate) const AES256: &str = "AES256";
/// AWSKms is used with SSE-KMS
pub(crate) const AWS_KMS: &str = "aws:kms";

/// Algorithm - represents valid SSE algorithms supported; currently only AES256 is supported
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Algorithm(pub String);

impl PartialEq<&str> for Algorithm {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Algorithm {
    pub fn string(&self) -> &str {
        &self.0
    }
}

/// UnmarshalXML - Unmarshals XML tag to valid SSE algorithm
impl<'de> Deserialize<'de> for Algorithm {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;

        match text.as_str() {
            AES256 => Ok(Algorithm(AES256.to_string())),
            AWS_KMS => Ok(Algorithm(AWS_KMS.to_string())),
            _ => Err(serde::de::Error::custom("Unknown SSE algorithm")),
        }
    }
}

/// MarshalXML - Marshals given SSE algorithm to valid XML
impl Serialize for Algorithm {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// EncryptionAction - for ApplyServerSideEncryptionByDefault XML tag
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct EncryptionAction {
    #[serde(rename = "SSEAlgorithm", default, skip_serializing_if = "algo_is_empty")]
    pub algorithm: Algorithm,
    #[serde(rename = "KMSMasterKeyID", default, skip_serializing_if = "String::is_empty")]
    pub master_key_id: String,
}

fn algo_is_empty(algorithm: &Algorithm) -> bool {
    algorithm.0.is_empty()
}

/// Rule - for ServerSideEncryptionConfiguration XML tag
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rule {
    #[serde(rename = "ApplyServerSideEncryptionByDefault", default)]
    pub(crate) default_encryption_action: EncryptionAction,
}

pub(crate) const XML_NS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

/// BucketSSEConfig - represents default bucket encryption configuration
// XMLName `ServerSideEncryptionConfiguration`: the root element name written to .minio.sys (Go cannot load any other)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "ServerSideEncryptionConfiguration")]
pub struct BucketSSEConfig {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub xmlns: String,
    #[serde(rename = "Rule", default)]
    pub rules: Vec<Rule>,
}

/// ParseBucketSSEConfig - Decodes given XML to a valid default bucket encryption config
pub fn parse_bucket_sse_config<R: Read>(mut reader: R) -> Result<BucketSSEConfig> {
    let mut text = String::new();
    reader.read_to_string(&mut text)?;
    let mut config: BucketSSEConfig = quick_xml::de::from_str(&text)?;

    // Validates server-side encryption config rules
    // Only one rule is allowed on AWS S3
    if config.rules.len() != 1 {
        return Err(anyhow!("only one server-side encryption rule is allowed at a time"));
    }

    for rule in &config.rules {
        match rule.default_encryption_action.algorithm.0.as_str() {
            AES256 => {
                if rule.default_encryption_action.master_key_id != "" {
                    return Err(anyhow!("MasterKeyID is allowed with aws:kms only"));
                }
            }
            AWS_KMS => {
                let key_id = &rule.default_encryption_action.master_key_id;
                if key_id == "" {
                    return Err(anyhow!("MasterKeyID is missing with aws:kms"));
                }
                let spaces = key_id.starts_with(' ') || key_id.ends_with(' ');
                if spaces {
                    return Err(anyhow!("MasterKeyID contains unsupported characters"));
                }
            }
            _ => {}
        }
    }

    if config.xmlns == "" {
        config.xmlns = XML_NS.to_string();
    }
    Ok(config)
}

/// ApplyOptions ask for specific features to be enabled,
/// when bucketSSEConfig is empty.
#[derive(Debug, Clone, Default)]
pub struct ApplyOptions {
    pub auto_encrypt: bool,
}

fn header_set(headers: &mut http::HeaderMap, key: &str, value: &str) {
    if let (Ok(key), Ok(value)) = (http::HeaderName::from_bytes(key.as_bytes()), http::HeaderValue::from_str(value)) {
        headers.insert(key, value);
    }
}

impl BucketSSEConfig {
    /// Apply applies the SSE bucket configuration on the given HTTP headers and
    /// sets the specified SSE headers.
    ///
    /// Apply does not overwrite any existing SSE headers. Further, it will
    /// set minimal SSE-KMS headers if autoEncrypt is true and the BucketSSEConfig
    /// is nil.
    // Go receiver may be nil; Rust: `b` is Option<&Self>.
    pub fn apply(config: Option<&BucketSSEConfig>, headers: &mut http::HeaderMap, options: ApplyOptions) {
        if crypto::requested(headers) {
            return;
        }
        let Some(config) = config else {
            if options.auto_encrypt {
                header_set(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS);
            }
            return;
        };

        match config.algo().0.as_str() {
            xhttp::AMZ_ENCRYPTION_AES => {
                header_set(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_AES);
            }
            xhttp::AMZ_ENCRYPTION_KMS => {
                header_set(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION, xhttp::AMZ_ENCRYPTION_KMS);
                header_set(headers, xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID, &config.key_id());
            }
            _ => {}
        }
    }

    /// Algo returns the SSE algorithm specified by the SSE configuration.
    pub fn algo(&self) -> Algorithm {
        for rule in &self.rules {
            return rule.default_encryption_action.algorithm.clone();
        }
        Algorithm(String::new())
    }

    /// KeyID returns the KMS key ID specified by the SSE configuration.
    /// If the SSE configuration does not specify SSE-KMS it returns an
    /// empty key ID.
    pub fn key_id(&self) -> String {
        for rule in &self.rules {
            let k = &rule.default_encryption_action.master_key_id;
            return k.strip_prefix(crypto::ARN_PREFIX).unwrap_or(k).to_string();
        }
        String::new()
    }
}
