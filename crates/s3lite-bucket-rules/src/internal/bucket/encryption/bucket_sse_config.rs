//! PORT OF go-src/internal/bucket/encryption/bucket-sse-config.go (171 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

use crate::internal::crypto;
use crate::internal::http as xhttp;

/// AES256 is used with SSE-S3
pub const AES256: &str = "AES256";
/// AWSKms is used with SSE-KMS
pub const AWSKms: &str = "aws:kms";

/// Algorithm - represents valid SSE algorithms supported; currently only AES256 is supported
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Algorithm(pub String);

impl PartialEq<&str> for Algorithm {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl Algorithm {
    pub fn String(&self) -> &str {
        &self.0
    }
}

/// UnmarshalXML - Unmarshals XML tag to valid SSE algorithm
impl<'de> Deserialize<'de> for Algorithm {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;

        match s.as_str() {
            AES256 => Ok(Algorithm(AES256.to_string())),
            AWSKms => Ok(Algorithm(AWSKms.to_string())),
            _ => Err(serde::de::Error::custom("Unknown SSE algorithm")),
        }
    }
}

/// MarshalXML - Marshals given SSE algorithm to valid XML
impl Serialize for Algorithm {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

/// EncryptionAction - for ApplyServerSideEncryptionByDefault XML tag
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EncryptionAction {
    #[serde(rename = "SSEAlgorithm", default, skip_serializing_if = "algo_is_empty")]
    pub Algorithm: Algorithm,
    #[serde(rename = "KMSMasterKeyID", default, skip_serializing_if = "String::is_empty")]
    pub MasterKeyID: String,
}

fn algo_is_empty(a: &Algorithm) -> bool {
    a.0.is_empty()
}

/// Rule - for ServerSideEncryptionConfiguration XML tag
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rule {
    #[serde(rename = "ApplyServerSideEncryptionByDefault", default)]
    pub DefaultEncryptionAction: EncryptionAction,
}

pub const xmlNS: &str = "http://s3.amazonaws.com/doc/2006-03-01/";

/// BucketSSEConfig - represents default bucket encryption configuration
// XMLName `ServerSideEncryptionConfiguration`: the root element name written to .minio.sys (Go cannot load any other)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "ServerSideEncryptionConfiguration")]
pub struct BucketSSEConfig {
    #[serde(rename = "@xmlns", default, skip_serializing_if = "String::is_empty")]
    pub XMLNS: String,
    #[serde(rename = "Rule", default)]
    pub Rules: Vec<Rule>,
}

/// ParseBucketSSEConfig - Decodes given XML to a valid default bucket encryption config
pub fn ParseBucketSSEConfig<R: Read>(mut r: R) -> Result<BucketSSEConfig> {
    let mut s = String::new();
    r.read_to_string(&mut s)?;
    let mut config: BucketSSEConfig = quick_xml::de::from_str(&s)?;

    // Validates server-side encryption config rules
    // Only one rule is allowed on AWS S3
    if config.Rules.len() != 1 {
        return Err(anyhow!("only one server-side encryption rule is allowed at a time"));
    }

    for rule in &config.Rules {
        match rule.DefaultEncryptionAction.Algorithm.0.as_str() {
            AES256 => {
                if rule.DefaultEncryptionAction.MasterKeyID != "" {
                    return Err(anyhow!("MasterKeyID is allowed with aws:kms only"));
                }
            }
            AWSKms => {
                let keyID = &rule.DefaultEncryptionAction.MasterKeyID;
                if keyID == "" {
                    return Err(anyhow!("MasterKeyID is missing with aws:kms"));
                }
                let spaces = keyID.starts_with(' ') || keyID.ends_with(' ');
                if spaces {
                    return Err(anyhow!("MasterKeyID contains unsupported characters"));
                }
            }
            _ => {}
        }
    }

    if config.XMLNS == "" {
        config.XMLNS = xmlNS.to_string();
    }
    Ok(config)
}

/// ApplyOptions ask for specific features to be enabled,
/// when bucketSSEConfig is empty.
#[derive(Debug, Clone, Default)]
pub struct ApplyOptions {
    pub AutoEncrypt: bool,
}

fn header_set(headers: &mut crate::vendor::net_http::Header, k: &str, v: &str) {
    headers.Set(k, v);
}

impl BucketSSEConfig {
    /// Apply applies the SSE bucket configuration on the given HTTP headers and
    /// sets the specified SSE headers.
    ///
    /// Apply does not overwrite any existing SSE headers. Further, it will
    /// set minimal SSE-KMS headers if autoEncrypt is true and the BucketSSEConfig
    /// is nil.
    // Go receiver may be nil; Rust: `b` is Option<&Self>.
    pub fn Apply(b: Option<&BucketSSEConfig>, headers: &mut crate::vendor::net_http::Header, opts: ApplyOptions) {
        if crypto::Requested(headers) {
            return;
        }
        let b = match b {
            None => {
                if opts.AutoEncrypt {
                    header_set(headers, xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionKMS);
                }
                return;
            }
            Some(b) => b,
        };

        match b.Algo().0.as_str() {
            xhttp::AmzEncryptionAES => {
                header_set(headers, xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionAES);
            }
            xhttp::AmzEncryptionKMS => {
                header_set(headers, xhttp::AmzServerSideEncryption, xhttp::AmzEncryptionKMS);
                header_set(headers, xhttp::AmzServerSideEncryptionKmsID, &b.KeyID());
            }
            _ => {}
        }
    }

    /// Algo returns the SSE algorithm specified by the SSE configuration.
    pub fn Algo(&self) -> Algorithm {
        for rule in &self.Rules {
            return rule.DefaultEncryptionAction.Algorithm.clone();
        }
        Algorithm(String::new())
    }

    /// KeyID returns the KMS key ID specified by the SSE configuration.
    /// If the SSE configuration does not specify SSE-KMS it returns an
    /// empty key ID.
    pub fn KeyID(&self) -> String {
        for rule in &self.Rules {
            let k = &rule.DefaultEncryptionAction.MasterKeyID;
            return k.strip_prefix(crypto::ARNPrefix).unwrap_or(k).to_string();
        }
        String::new()
    }
}
