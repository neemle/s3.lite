//! PORT OF go-src/cmd/signature-v4-parser.go (306 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;

use chrono::{DateTime, Utc};
use crate::vendor::net_http as http;
use crate::vendor::net_url as url; // net/url
use crate::internal::auth;
use crate::internal::http as xhttp;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// anonymous `scope struct { date time.Time; region, service, request string }` of credentialHeader
#[derive(Debug, Clone, Default)]
pub struct credentialHeaderScope {
    pub date: Timestamp,
    pub region: String,
    pub service: String,
    pub request: String,
}

// credentialHeader data type represents structured form of Credential
// string from authorization header.
#[derive(Debug, Clone, Default)]
pub struct credentialHeader {
    pub accessKey: String,
    pub scope: credentialHeaderScope,
}

impl credentialHeader {
    // Return scope string.
    pub fn getScope(&self) -> String {
        let c = self;
        vec![
            c.scope.date.to_date_stamp(),
            c.scope.region.clone(),
            c.scope.service.clone(),
            c.scope.request.clone(),
        ].join(SlashSeparator)
    }
}

impl AuthCtx<'_> {
    pub async fn getReqAccessKeyV4(&self, r: &http::Request, region: &str, stype: serviceType) -> (auth::Credentials, bool, APIErrorCode) {
        let (mut ch, mut s3Err) = parseCredentialHeader(&("Credential=".to_string() + &r.Form.Get(xhttp::AmzCredential)), region, stype);
        if s3Err != ErrNone {
            // Strip off the Algorithm prefix.
            let authz = r.Header.Get("Authorization");
            let v4Auth = authz.strip_prefix(signV4Algorithm).unwrap_or(&authz);
            let authFields: Vec<&str> = v4Auth.trim().split(",").collect();
            if authFields.len() != 3 {
                return (auth::Credentials::default(), false, ErrMissingFields);
            }
            let (ch2, s3Err2) = parseCredentialHeader(authFields[0], region, stype);
            ch = ch2;
            s3Err = s3Err2;
            if s3Err != ErrNone {
                return (auth::Credentials::default(), false, s3Err);
            }
        }
        self.checkKeyValid(r, &ch.accessKey).await
    }
}

pub async fn getReqAccessKeyV4(r: &http::Request, region: &str, stype: serviceType) -> (auth::Credentials, bool, APIErrorCode) {
    AuthCtx::global().getReqAccessKeyV4(r, region, stype).await
}

// parse credentialHeader string into its structured form.
pub fn parseCredentialHeader(credElement: &str, region: &str, stype: serviceType) -> (credentialHeader, APIErrorCode) {
    let ch = credentialHeader::default();
    let mut region = region.to_string();
    let creds: Vec<&str> = credElement.trim().splitn(2, "=").collect();
    if creds.len() != 2 {
        return (ch, ErrMissingFields);
    }
    if creds[0] != "Credential" {
        return (ch, ErrMissingCredTag);
    }
    let mut credElements: Vec<&str> = creds[1].trim().trim_end_matches(SlashSeparator).split(SlashSeparator).collect();
    if credElements.len() < 5 {
        return (ch, ErrCredMalformed);
    }
    let accessKey = credElements[..credElements.len() - 4].join(SlashSeparator); // The access key may contain one or more `/`
    if !auth::IsAccessKeyValid(&accessKey) {
        return (ch, ErrInvalidAccessKeyID);
    }
    // Save access key id.
    let mut cred = credentialHeader {
        accessKey: accessKey,
        ..Default::default()
    };
    credElements = credElements[credElements.len() - 4..].to_vec();
    cred.scope.date = match s3lite_time::Timestamp::parse_date_stamp(credElements[0]) {
        Ok(d) => d,
        Err(_) => return (ch, ErrMalformedCredentialDate),
    };

    cred.scope.region = credElements[1].to_string();
    // Verify if region is valid.
    let sRegion = cred.scope.region.clone();
    // Region is set to be empty, we use whatever was sent by the
    // request and proceed further. This is a work-around to address
    // an important problem for ListBuckets() getting signed with
    // different regions.
    if region == "" {
        region = sRegion.clone();
    }
    // Should validate region, only if region is set.
    if !isValidRegion(&sRegion, &region) {
        return (ch, ErrAuthorizationHeaderMalformed);
    }
    if credElements[2] != stype.0 {
        if stype == serviceSTS {
            return (ch, ErrInvalidServiceSTS);
        }
        return (ch, ErrInvalidServiceS3);
    }
    cred.scope.service = credElements[2].to_string();
    if credElements[3] != "aws4_request" {
        return (ch, ErrInvalidRequestVersion);
    }
    cred.scope.request = credElements[3].to_string();
    (cred, ErrNone)
}

// Parse signature from signature tag.
pub fn parseSignature(signElement: &str) -> (String, APIErrorCode) {
    let signFields: Vec<&str> = signElement.trim().split("=").collect();
    if signFields.len() != 2 {
        return (String::new(), ErrMissingFields);
    }
    if signFields[0] != "Signature" {
        return (String::new(), ErrMissingSignTag);
    }
    if signFields[1] == "" {
        return (String::new(), ErrMissingFields);
    }
    let signature = signFields[1].to_string();
    (signature, ErrNone)
}

// Parse slice of signed headers from signed headers tag.
pub fn parseSignedHeader(signedHdrElement: &str) -> (Option<Vec<String>>, APIErrorCode) {
    let signedHdrFields: Vec<&str> = signedHdrElement.trim().split("=").collect();
    if signedHdrFields.len() != 2 {
        return (None, ErrMissingFields);
    }
    if signedHdrFields[0] != "SignedHeaders" {
        return (None, ErrMissingSignHeadersTag);
    }
    if signedHdrFields[1] == "" {
        return (None, ErrMissingFields);
    }
    let signedHeaders: Vec<String> = signedHdrFields[1].split(";").map(|s| s.to_string()).collect();
    (Some(signedHeaders), ErrNone)
}

// signValues data type represents structured form of AWS Signature V4 header.
#[derive(Debug, Clone, Default)]
pub struct signValues {
    pub Credential: credentialHeader,
    pub SignedHeaders: Vec<String>,
    pub Signature: String,
}

// preSignValues data type represents structured form of AWS Signature V4 query string.
#[derive(Debug, Clone, Default)]
pub struct preSignValues {
    pub signValues: signValues,
    pub Date: Timestamp,
    pub Expires: Duration,
}

// embedded struct promotion
impl std::ops::Deref for preSignValues {
    type Target = signValues;
    fn deref(&self) -> &signValues {
        &self.signValues
    }
}

impl std::ops::DerefMut for preSignValues {
    fn deref_mut(&mut self) -> &mut signValues {
        &mut self.signValues
    }
}

// Parses signature version '4' query string of the following form.
//
//	querystring = X-Amz-Algorithm=algorithm
//	querystring += &X-Amz-Credential= urlencode(accessKey + '/' + credential_scope)
//	querystring += &X-Amz-Date=date
//	querystring += &X-Amz-Expires=timeout interval
//	querystring += &X-Amz-SignedHeaders=signed_headers
//	querystring += &X-Amz-Signature=signature
//
// verifies if any of the necessary query params are missing in the presigned request.
pub fn doesV4PresignParamsExist(query: &url::Values) -> APIErrorCode {
    let v4PresignQueryParams = [xhttp::AmzAlgorithm, xhttp::AmzCredential, xhttp::AmzSignature, xhttp::AmzDate, xhttp::AmzSignedHeaders, xhttp::AmzExpires];
    for v4PresignQueryParam in v4PresignQueryParams.iter() {
        if !query.contains_key(*v4PresignQueryParam) {
            return ErrInvalidQueryParams;
        }
    }
    ErrNone
}

// Parses all the presigned signature values into separate elements.
pub fn parsePreSignV4(query: &url::Values, region: &str, stype: serviceType) -> (preSignValues, APIErrorCode) {
    let psv = preSignValues::default();
    // verify whether the required query params exist.
    let mut aec = doesV4PresignParamsExist(query);
    if aec != ErrNone {
        return (psv, aec);
    }

    // Verify if the query algorithm is supported or not.
    if query.Get(xhttp::AmzAlgorithm) != signV4Algorithm {
        return (psv, ErrInvalidQuerySignatureAlgo);
    }

    // Initialize signature version '4' structured header.
    let mut preSignV4Values = preSignValues::default();

    // Save credential.
    let (c, a) = parseCredentialHeader(&("Credential=".to_string() + &query.Get(xhttp::AmzCredential)), region, stype);
    preSignV4Values.Credential = c;
    aec = a;
    if aec != ErrNone {
        return (psv, aec);
    }

    // Save date in native time.Time.
    preSignV4Values.Date = match s3lite_time::Timestamp::parse_iso8601_basic(&query.Get(xhttp::AmzDate)) {
        Ok(d) => d,
        Err(_) => return (psv, ErrMalformedPresignedDate),
    };

    // Save expires in native time.Duration.
    let expiresStr = query.Get(xhttp::AmzExpires) + "s";
    let expires = match s3lite_time::parse_signed_duration(&expiresStr) {
        Ok(d) => d,
        Err(_) => return (psv, ErrMalformedExpires),
    };
    if expires.is_negative() {
        return (psv, ErrNegativeExpires);
    }
    preSignV4Values.Expires = expires.to_std();

    // Check if Expiry time is less than 7 days (value in seconds).
    if preSignV4Values.Expires.as_secs_f64() > 604800.0 {
        return (psv, ErrMaximumExpires);
    }

    if preSignV4Values.Date.is_zero() || preSignV4Values.Date == *timeSentinel {
        return (psv, ErrMalformedPresignedDate);
    }

    // Save signed headers.
    let (sh, a) = parseSignedHeader(&("SignedHeaders=".to_string() + &query.Get(xhttp::AmzSignedHeaders)));
    preSignV4Values.SignedHeaders = sh.unwrap_or_default();
    aec = a;
    if aec != ErrNone {
        return (psv, aec);
    }

    // Save signature.
    let (sig, a) = parseSignature(&("Signature=".to_string() + &query.Get(xhttp::AmzSignature)));
    preSignV4Values.Signature = sig;
    aec = a;
    if aec != ErrNone {
        return (psv, aec);
    }

    // Return structured form of signature query string.
    (preSignV4Values, ErrNone)
}

// Parses signature version '4' header of the following form.
//
//	Authorization: algorithm Credential=accessKeyID/credScope, \
//	        SignedHeaders=signedHeaders, Signature=signature
pub fn parseSignV4(v4Auth: &str, region: &str, stype: serviceType) -> (signValues, APIErrorCode) {
    let sv = signValues::default();
    // credElement is fetched first to skip replacing the space in access key.
    let first = v4Auth.trim().split(",").next().unwrap_or("");
    let credElement = first.strip_prefix(signV4Algorithm).unwrap_or(first).to_string();
    // Replace all spaced strings, some clients can send spaced
    // parameters and some won't. So we pro-actively remove any spaces
    // to make parsing easier.
    let v4Auth = v4Auth.replace(" ", "");
    if v4Auth == "" {
        return (sv, ErrAuthHeaderEmpty);
    }

    // Verify if the header algorithm is supported or not.
    if !v4Auth.starts_with(signV4Algorithm) {
        return (sv, ErrSignatureVersionNotSupported);
    }

    // Strip off the Algorithm prefix.
    let v4Auth = v4Auth.strip_prefix(signV4Algorithm).unwrap_or(&v4Auth).to_string();
    let authFields: Vec<&str> = v4Auth.trim().split(",").collect();
    if authFields.len() != 3 {
        return (sv, ErrMissingFields);
    }

    // Initialize signature version '4' structured header.
    let mut signV4Values = signValues::default();

    // Save credential values.
    let (c, mut s3Err) = parseCredentialHeader(credElement.trim(), region, stype);
    signV4Values.Credential = c;
    if s3Err != ErrNone {
        return (sv, s3Err);
    }

    // Save signed headers.
    let (sh, s3Err) = parseSignedHeader(authFields[1]);
    signV4Values.SignedHeaders = sh.unwrap_or_default();
    if s3Err != ErrNone {
        return (sv, s3Err);
    }

    // Save signature.
    let (sig, s3Err) = parseSignature(authFields[2]);
    signV4Values.Signature = sig;
    if s3Err != ErrNone {
        return (sv, s3Err);
    }

    // Return the structure here.
    (signV4Values, ErrNone)
}
