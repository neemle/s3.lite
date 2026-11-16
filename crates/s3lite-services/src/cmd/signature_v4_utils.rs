//! PORT OF go-src/cmd/signature-v4-utils.go (315 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use hmac::{Hmac, Mac};
use crate::vendor::net_http as http;
use crate::internal::auth;
use crate::internal::hash::sha256;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::pkg::policy;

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

// http Header "x-amz-content-sha256" == "UNSIGNED-PAYLOAD" indicates that the
// client did not calculate sha256 of the payload.
pub const unsignedPayload: &str = "UNSIGNED-PAYLOAD";

// http Header "x-amz-content-sha256" == "STREAMING-UNSIGNED-PAYLOAD-TRAILER" indicates that the
// client did not calculate sha256 of the payload and there is a trailer.
pub const unsignedPayloadTrailer: &str = "STREAMING-UNSIGNED-PAYLOAD-TRAILER";

// skipContentSha256Cksum returns true if caller needs to skip
// payload checksum, false if not.
pub fn skipContentSha256Cksum(r: &http::Request) -> bool {
    let v: Option<Vec<String>>;

    if isRequestPresignedSignatureV4(r) {
        let mut vv = r.Form.get(xhttp::AmzContentSha256).cloned();
        if vv.is_none() {
            vv = r.Header.get(xhttp::AmzContentSha256).cloned();
        }
        v = vv;
    } else {
        v = r.Header.get(xhttp::AmzContentSha256).cloned();
    }

    // Skip if no header was set.
    let v = match v {
        None => return true,
        Some(v) => v,
    };

    // If x-amz-content-sha256 is set and the value is not
    // 'UNSIGNED-PAYLOAD' we should validate the content sha256.
    let v0 = v[0].as_str();
    if v0 == unsignedPayload || v0 == unsignedPayloadTrailer {
        return true;
    } else if v0 == emptySHA256 {
        // some broken clients set empty-sha256
        // with > 0 content-length in the body,
        // we should skip such clients and allow
        // blindly such insecure clients only if
        // S3 strict compatibility is disabled.

        // We return true only in situations when
        // deployment has asked s3.lite to allow for
        // such broken clients and content-length > 0.
        return r.ContentLength > 0 && !app().rt.server_ctxt.read().StrictS3Compat;
    }
    false
}

// Returns SHA256 for calculating canonical-request.
pub fn getContentSha256Cksum(r: &http::Request, stype: serviceType) -> String {
    if stype == serviceSTS {
        // io.ReadAll(io.LimitReader(r.Body, stsRequestBodyLimit))
        let payload = match r.Body.ReadAllLimited(stsRequestBodyLimit as u64) {
            Ok(p) => p,
            Err(err) => {
                logger::CriticalIf(&GlobalContext, Some(&err), &[]);
                Vec::new()
            }
        };
        let sum256 = sha256::Sum256(&payload);
        // r.Body = io.NopCloser(bytes.NewReader(payload))
        r.Body.Replace(payload); // TODO(port): needs interior mutability on http::Request.Body
        return hex::encode(sum256);
    }

    let defaultSha256Cksum: &str;
    let v: Option<Vec<String>>;

    // For a presigned request we look at the query param for sha256.
    if isRequestPresignedSignatureV4(r) {
        // X-Amz-Content-Sha256, if not set in presigned requests, checksum
        // will default to 'UNSIGNED-PAYLOAD'.
        defaultSha256Cksum = unsignedPayload;
        let mut vv = r.Form.get(xhttp::AmzContentSha256).cloned();
        if vv.is_none() {
            vv = r.Header.get(xhttp::AmzContentSha256).cloned();
        }
        v = vv;
    } else {
        // X-Amz-Content-Sha256, if not set in signed requests, checksum
        // will default to sha256([]byte("")).
        defaultSha256Cksum = emptySHA256;
        v = r.Header.get(xhttp::AmzContentSha256).cloned();
    }

    // We found 'X-Amz-Content-Sha256' return the captured value.
    if let Some(v) = v {
        return v[0].clone();
    }

    // We couldn't find 'X-Amz-Content-Sha256'.
    defaultSha256Cksum.to_string()
}

// isValidRegion - verify if incoming region value is valid with configured Region.
pub fn isValidRegion(reqRegion: &str, confRegion: &str) -> bool {
    let mut reqRegion = reqRegion;
    let mut confRegion = confRegion;
    if confRegion == "" {
        return true;
    }
    if confRegion == "US" {
        confRegion = globalSrvDefaultRegion;
    }
    // Some older s3 clients set region as "US" instead of
    // globalSrvDefaultRegion, handle it.
    if reqRegion == "US" {
        reqRegion = globalSrvDefaultRegion;
    }
    reqRegion == confRegion
}

impl AuthCtx<'_> {
    // check if the access key is valid and recognized, additionally
    // also returns if the access key is owner/admin.
    pub async fn checkKeyValid(&self, r: &http::Request, accessKey: &str) -> (auth::Credentials, bool, APIErrorCode) {
        let mut cred = self.iam.active_cred.read().clone();
        if cred.AccessKey != accessKey {
            let iamSys = self.iam.iam_sys.read().clone().unwrap();
            if !iamSys.Initialized() {
                // Check if server has initialized, then only proceed
                // to check for IAM users otherwise its okay for clients
                // to retry with 503 errors when server is coming up.
                return (auth::Credentials::default(), false, ErrIAMNotInitialized);
            }

            // Check if the access key is part of users credentials.
            let res = iamSys.CheckKey(&r.Context(), accessKey).await;
            let (u, ok) = match res {
                Ok(v) => v,
                Err(_) => return (auth::Credentials::default(), false, ErrIAMNotInitialized),
            };
            if !ok {
                // Credentials could be valid but disabled - return a different
                // error in such a scenario.
                if u.Credentials.Status == auth::AccountOff {
                    return (cred, false, ErrAccessKeyDisabled);
                }
                return (cred, false, ErrInvalidAccessKeyID);
            }
            cred = u.Credentials.clone();
        }

        let (claims, s3Err) = self.checkClaimsFromToken(r, &cred);
        if s3Err != ErrNone {
            return (cred, false, s3Err);
        }
        cred.Claims = claims.clone().unwrap_or_default();

        let mut owner = cred.AccessKey == self.iam.active_cred.read().AccessKey || (cred.ParentUser == self.iam.active_cred.read().AccessKey && cred.AccessKey != siteReplicatorSvcAcc);
        if owner && !self.cfg.api_config.permitRootAccess() {
            // We disable root access and its service accounts if asked for.
            return (cred, owner, ErrAccessKeyDisabled);
        }

        if claims.as_ref().map_or(false, |c| c.contains_key(policy::SessionPolicyName)) {
            owner = false;
        }

        (cred, owner, ErrNone)
    }
}

pub async fn checkKeyValid(r: &http::Request, accessKey: &str) -> (auth::Credentials, bool, APIErrorCode) {
    AuthCtx::global().checkKeyValid(r, accessKey).await
}

// sumHMAC calculate hmac between two input byte array.
pub fn sumHMAC(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut hash = <Hmac<sha2::Sha256> as Mac>::new_from_slice(key).unwrap();
    hash.update(data);
    hash.finalize().into_bytes().to_vec()
}

// extractSignedHeaders extract signed headers from Authorization header
pub fn extractSignedHeaders(signedHeaders: &[String], r: &http::Request) -> (Option<http::Header>, APIErrorCode) {
    let reqHeaders = &r.Header;
    let reqQueries = &r.Form;
    // find whether "host" is part of list of signed headers.
    // if not return ErrUnsignedHeaders. "host" is mandatory.
    if !signedHeaders.iter().any(|h| h == "host") {
        return (None, ErrUnsignedHeaders);
    }
    let mut extractedSignedHeaders = http::Header::default();
    for header in signedHeaders.iter() {
        // `host` will not be found in the headers, can be found in r.Host.
        // but its always necessary that the list of signed headers containing host in it.
        let mut val = reqHeaders.get(&http::CanonicalHeaderKey(header)).cloned();
        if let Some(v) = &val {
            // Canonicalization comma-joins repeated header fields, so a signature
            // over the single value "/src/a,tail" also verifies a request carrying
            // ["/src/a", "tail"]. The copy handlers read only Header.Get, so that
            // rewrite would copy a different source than the one signed. Reject a
            // repeated x-amz-copy-source; a single value may still contain commas.
            if v.len() > 1 && header.eq_ignore_ascii_case(&xhttp::AmzCopySource.to_lowercase()) {
                return (None, ErrInvalidCopySource);
            }
        } else {
            // try to set headers from Query String
            val = reqQueries.get(header).cloned();
        }
        if let Some(val) = val {
            extractedSignedHeaders.insert(http::CanonicalHeaderKey(header), val);
            continue;
        }
        match header.as_str() {
            "expect" => {
                // Golang http server strips off 'Expect' header, if the
                // client sent this as part of signed headers we need to
                // handle otherwise we would see a signature mismatch.
                // `aws-cli` sets this as part of signed headers.
                //
                // According to
                // http://www.w3.org/Protocols/rfc2616/rfc2616-sec14.html#sec14.20
                // Expect header is always of form:
                //
                //   Expect       =  "Expect" ":" 1#expectation
                //   expectation  =  "100-continue" | expectation-extension
                //
                // So it safe to assume that '100-continue' is what would
                // be sent, for the time being keep this work around.
                // Adding a *TODO* to remove this later when Golang server
                // doesn't filter out the 'Expect' header.
                extractedSignedHeaders.Set(header, "100-continue");
            }
            "host" => {
                // Go http server removes "host" from Request.Header
                extractedSignedHeaders.Set(header, &r.Host);
            }
            "transfer-encoding" => {
                // Go http server removes "host" from Request.Header
                extractedSignedHeaders.insert(http::CanonicalHeaderKey(header), r.TransferEncoding.clone());
            }
            "content-length" => {
                // Signature-V4 spec excludes Content-Length from signed headers list for signature calculation.
                // But some clients deviate from this rule. Hence we consider Content-Length for signature
                // calculation to be compatible with such clients.
                extractedSignedHeaders.Set(header, &r.ContentLength.to_string());
            }
            _ => {
                return (None, ErrUnsignedHeaders);
            }
        }
    }
    (Some(extractedSignedHeaders), ErrNone)
}

// Trim leading and trailing spaces and replace sequential spaces with one space, following Trimall()
// in http://docs.aws.amazon.com/general/latest/gr/sigv4-create-canonical-request.html
pub fn signV4TrimAll(input: &str) -> String {
    // Compress adjacent spaces (a space is determined by
    // unicode.IsSpace() internally here) to one space and return
    input.split_whitespace().collect::<Vec<&str>>().join(" ")
}

// checkUnsignedHeaders rejects any x-amz-* request header that is not covered by
// the SigV4 signed-headers list. AWS S3 requires every x-amz-* header to be
// signed and returns AccessDenied ("There were headers present in the request
// which were not signed") otherwise. Enforcing the same here prevents an
// unsigned x-amz-* header (for example x-amz-copy-source) from changing the
// semantics of an already-signed or presigned request: without this check a
// presigned PUT grant could be turned into a server-side copy that reads any
// object the signing key can reach.
//
// Only headers actually sent by the client are inspected. Server-synthesized
// x-amz-* headers (e.g. x-amz-tagging derived from a request body) are set
// after signature verification and therefore never reach this walk.
pub fn checkUnsignedHeaders(signedHeadersMap: &http::Header, r: &http::Request) -> APIErrorCode {
    // check headers that arrived on the request
    for (k, _) in r.Header.iter() {
        if !stringsHasPrefixFold(k, "X-Amz-") {
            continue;
        }
        // X-Amz-Content-Sha256 carries the payload hash, not an operation or
        // authorization input, and is handled specially: for presigned requests
        // it is read from the query string (getContentSha256Cksum) and any
        // header copy is ignored, while for signed requests it is bound into the
        // string-to-sign as the payload hash, so a tampered value fails
        // signature verification regardless of the signed-headers list. Some
        // clients send it as an unsigned header, so exempt it to preserve
        // compatibility without weakening the operation-header protection.
        if k.eq_ignore_ascii_case(xhttp::AmzContentSha256) {
            continue;
        }
        // The header must be a member of the signed-headers list. Testing
        // membership (not value equality) is essential: an unsigned header whose
        // first value is empty would otherwise compare equal to the empty string
        // returned for an absent key and slip through.
        if !signedHeadersMap.contains_key(&http::CanonicalHeaderKey(k)) {
            return ErrUnsignedHeaders;
        }
    }

    ErrNone
}
