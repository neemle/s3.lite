//! PORT OF go-src/cmd/sts-errors.go (174 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::internal::http as xhttp;
use crate::internal::logger;
// TODO(port): net/http, encoding/xml placeholders
use crate::vendor::net_http as nethttp;
use crate::vendor::xml;

// writeSTSErrorResponse writes error headers
pub fn writeSTSErrorResponse(ctx: impl crate::vendor::context::AsCtx, w: &mut dyn nethttp::ResponseWriter, errCode: STSErrorCode, err: Option<&anyhow::Error>) {
        let ctx = crate::vendor::context::AsCtx::as_ctx(&ctx);
    let stsErr = stsErrCodes.ToSTSErr(errCode);

    // Generate error response.
    let mut stsErrorResponse = STSErrorResponse::default();
    stsErrorResponse.Error.Code = stsErr.Code.clone();
    stsErrorResponse.RequestID = w.Header().Get(xhttp::AmzRequestID);
    stsErrorResponse.Error.Message = stsErr.Description.clone();
    if let Some(err) = err {
        stsErrorResponse.Error.Message = err.to_string();
    }
    if errCode == ErrSTSInternalError || errCode == ErrSTSUpstreamError {
        stsLogIf(&ctx, err, &[logger::ErrorKind]);
    }
    let encodedErrorResponse = encodeResponse(&stsErrorResponse);
    writeResponse(w, stsErr.HTTPStatusCode as i32, encodedErrorResponse, mimeXML);
}

// STSError structure
#[derive(Clone, Default, Debug)]
pub struct STSError {
    pub Code: String,
    pub Description: String,
    pub HTTPStatusCode: isize,
}

// Error (anonymous struct in STSErrorResponse)
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct STSErrorResponseError {
    #[serde(rename = "Type")]
    pub Type: String,
    #[serde(rename = "Code")]
    pub Code: String,
    #[serde(rename = "Message")]
    pub Message: String,
}

// STSErrorResponse - error response format
// xml namespace: https://sts.amazonaws.com/doc/2011-06-15/ ErrorResponse
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(rename = "ErrorResponse")]
pub struct STSErrorResponse {
    #[serde(skip)]
    pub XMLName: xml::Name,
    #[serde(rename = "Error")]
    pub Error: STSErrorResponseError,
    #[serde(rename = "RequestId")]
    pub RequestID: String,
}

// STSErrorCode type of error status.
pub type STSErrorCode = isize;

//go:generate stringer -type=STSErrorCode -trimprefix=Err $GOFILE

// Error codes, non exhaustive list - http://docs.aws.amazon.com/STS/latest/APIReference/API_AssumeRoleWithSAML.html
pub const ErrSTSNone: STSErrorCode = 0;
pub const ErrSTSAccessDenied: STSErrorCode = 1;
pub const ErrSTSMissingParameter: STSErrorCode = 2;
pub const ErrSTSInvalidParameterValue: STSErrorCode = 3;
pub const ErrSTSWebIdentityExpiredToken: STSErrorCode = 4;
pub const ErrSTSClientGrantsExpiredToken: STSErrorCode = 5;
pub const ErrSTSInvalidClientGrantsToken: STSErrorCode = 6;
pub const ErrSTSMalformedPolicyDocument: STSErrorCode = 7;
pub const ErrSTSInsecureConnection: STSErrorCode = 8;
pub const ErrSTSInvalidClientCertificate: STSErrorCode = 9;
pub const ErrSTSTooManyIntermediateCAs: STSErrorCode = 10;
pub const ErrSTSNotInitialized: STSErrorCode = 11;
pub const ErrSTSIAMNotInitialized: STSErrorCode = 12;
pub const ErrSTSUpstreamError: STSErrorCode = 13;
pub const ErrSTSInternalError: STSErrorCode = 14;

pub struct stsErrorCodeMap(pub HashMap<STSErrorCode, STSError>);

impl stsErrorCodeMap {
    pub fn ToSTSErr(&self, errCode: STSErrorCode) -> STSError {
        match self.0.get(&errCode) {
            None => self.0.get(&ErrSTSInternalError).cloned().unwrap_or_default(),
            Some(apiErr) => apiErr.clone(),
        }
    }
}

// error code to STSError structure, these fields carry respective
// descriptions for all the error responses.
pub static stsErrCodes: LazyLock<stsErrorCodeMap> = LazyLock::new(|| {
    let mut m: HashMap<STSErrorCode, STSError> = HashMap::new();
    m.insert(
        ErrSTSAccessDenied,
        STSError {
            Code: "AccessDenied".to_string(),
            Description: "Generating temporary credentials not allowed for this request.".to_string(),
            HTTPStatusCode: nethttp::StatusForbidden as isize,
        },
    );
    m.insert(
        ErrSTSMissingParameter,
        STSError {
            Code: "MissingParameter".to_string(),
            Description: "A required parameter for the specified action is not supplied.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSInvalidParameterValue,
        STSError {
            Code: "InvalidParameterValue".to_string(),
            Description: "An invalid or out-of-range value was supplied for the input parameter.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSWebIdentityExpiredToken,
        STSError {
            Code: "ExpiredToken".to_string(),
            Description: "The web identity token that was passed is expired or is not valid. Get a new identity token from the identity provider and then retry the request.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSClientGrantsExpiredToken,
        STSError {
            Code: "ExpiredToken".to_string(),
            Description: "The client grants that was passed is expired or is not valid. Get a new client grants token from the identity provider and then retry the request.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSInvalidClientGrantsToken,
        STSError {
            Code: "InvalidClientGrantsToken".to_string(),
            Description: "The client grants token that was passed could not be validated by s3.lite.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSMalformedPolicyDocument,
        STSError {
            Code: "MalformedPolicyDocument".to_string(),
            Description: "The request was rejected because the policy document was malformed.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSInsecureConnection,
        STSError {
            Code: "InsecureConnection".to_string(),
            Description: "The request was made over a plain HTTP connection. A TLS connection is required.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSInvalidClientCertificate,
        STSError {
            Code: "InvalidClientCertificate".to_string(),
            Description: "The provided client certificate is invalid. Retry with a different certificate.".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSTooManyIntermediateCAs,
        STSError {
            Code: "TooManyIntermediateCAs".to_string(),
            Description: "The provided client certificate contains too many intermediate CA certificates".to_string(),
            HTTPStatusCode: nethttp::StatusBadRequest as isize,
        },
    );
    m.insert(
        ErrSTSNotInitialized,
        STSError {
            Code: "STSNotInitialized".to_string(),
            Description: "STS API not initialized, please try again.".to_string(),
            HTTPStatusCode: nethttp::StatusServiceUnavailable as isize,
        },
    );
    m.insert(
        ErrSTSIAMNotInitialized,
        STSError {
            Code: "STSIAMNotInitialized".to_string(),
            Description: "STS IAM not initialized, please try again.".to_string(),
            HTTPStatusCode: nethttp::StatusServiceUnavailable as isize,
        },
    );
    m.insert(
        ErrSTSUpstreamError,
        STSError {
            Code: "InternalError".to_string(),
            Description: "An upstream service required for this operation failed - please try again or contact an administrator.".to_string(),
            HTTPStatusCode: nethttp::StatusInternalServerError as isize,
        },
    );
    m.insert(
        ErrSTSInternalError,
        STSError {
            Code: "InternalError".to_string(),
            Description: "We encountered an internal error generating credentials, please try again.".to_string(),
            HTTPStatusCode: nethttp::StatusInternalServerError as isize,
        },
    );
    stsErrorCodeMap(m)
});
