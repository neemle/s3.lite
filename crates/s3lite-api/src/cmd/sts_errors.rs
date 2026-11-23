//! PORT OF go-src/cmd/sts-errors.go (174 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use s3lite_services::cmd::encode_response;
use s3lite_xl_storage::cmd::rename;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::Serialize;

use s3lite_xmlio as xml;

// stsErrorBody is the status and the XML body of the error reply of an STS error code: the message is the one of the
// error when there is one, else the description of the code.
pub fn sts_error_body(request_id: &str, err_code: STSErrorCode, err: Option<&anyhow::Error>) -> (u16, Vec<u8>) {
    let sts_err = STS_ERR_CODES.to_sts_err(err_code);

    // Generate error response.
    let mut sts_error_response = STSErrorResponse::default();
    sts_error_response.error.code = sts_err.code.clone();
    sts_error_response.request_id = request_id.to_string();
    sts_error_response.error.message = err.map_or(sts_err.description, ToString::to_string);
    (sts_err.http_status_code as u16, encode_response(&sts_error_response))
}

// stsThrottledBody is the XML body of the reply to a throttled login (the status is 429).
pub fn sts_throttled_body(request_id: &str) -> Vec<u8> {
    let mut sts_error_response = STSErrorResponse::default();
    sts_error_response.error.code = "ThrottlingException".to_string();
    sts_error_response.error.message = "Request throttled, please retry later.".to_string();
    sts_error_response.request_id = request_id.to_string();
    encode_response(&sts_error_response)
}

// STSError structure
#[derive(Clone, Default, Debug)]
pub(crate) struct STSError {
    pub code: String,
    pub description: String,
    pub http_status_code: isize,
}

// Error (anonymous struct in STSErrorResponse)
#[derive(Clone, Default, Debug, Serialize)]
pub struct STSErrorResponseError {
    #[serde(rename = "Type")]
    pub type_: String,
    #[serde(rename = "Code")]
    pub code: String,
    #[serde(rename = "Message")]
    pub message: String,
}

// STSErrorResponse - error response format
// xml namespace: https://sts.amazonaws.com/doc/2011-06-15/ ErrorResponse
#[derive(Clone, Default, Debug, Serialize)]
#[serde(rename = "ErrorResponse")]
pub struct STSErrorResponse {
    #[serde(skip)]
    pub xml_name: xml::Name,
    #[serde(rename = "Error")]
    pub error: STSErrorResponseError,
    #[serde(rename = "RequestId")]
    pub request_id: String,
}

// STSErrorCode type of error status.
pub(crate) type STSErrorCode = isize;

//go:generate stringer -type=STSErrorCode -trimprefix=Err $GOFILE

pub const ERR_STS_ACCESS_DENIED: STSErrorCode = 1;
pub const ERR_STS_MISSING_PARAMETER: STSErrorCode = 2;
pub const ERR_STS_INVALID_PARAMETER_VALUE: STSErrorCode = 3;
pub const ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN: STSErrorCode = 4;
pub const ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN: STSErrorCode = 5;
pub const ERR_STS_INVALID_CLIENT_GRANTS_TOKEN: STSErrorCode = 6;
pub const ERR_STS_MALFORMED_POLICY_DOCUMENT: STSErrorCode = 7;
pub const ERR_STS_INSECURE_CONNECTION: STSErrorCode = 8;
pub const ERR_STS_INVALID_CLIENT_CERTIFICATE: STSErrorCode = 9;
pub const ERR_STS_TOO_MANY_INTERMEDIATE_C_AS: STSErrorCode = 10;
pub const ERR_STS_NOT_INITIALIZED: STSErrorCode = 11;
pub const ERR_STSIAM_NOT_INITIALIZED: STSErrorCode = 12;
pub const ERR_STS_UPSTREAM_ERROR: STSErrorCode = 13;
pub const ERR_STS_INTERNAL_ERROR: STSErrorCode = 14;

pub(crate) struct StsErrorCodeMap(pub HashMap<STSErrorCode, STSError>);

impl StsErrorCodeMap {
    pub(crate) fn to_sts_err(&self, err_code: STSErrorCode) -> STSError {
        match self.0.get(&err_code) {
            None => self.0.get(&ERR_STS_INTERNAL_ERROR).cloned().unwrap_or_default(),
            Some(api_err) => api_err.clone(),
        }
    }
}

// error code to STSError structure, these fields carry respective
// descriptions for all the error responses.
pub(crate) static STS_ERR_CODES: LazyLock<StsErrorCodeMap> = LazyLock::new(|| {
    let mut table: HashMap<STSErrorCode, STSError> = HashMap::new();
    table.insert(
        ERR_STS_ACCESS_DENIED,
        STSError {
            code: "AccessDenied".to_string(),
            description: "Generating temporary credentials not allowed for this request.".to_string(),
            http_status_code: 403,
        },
    );
    table.insert(
        ERR_STS_MISSING_PARAMETER,
        STSError {
            code: "MissingParameter".to_string(),
            description: "A required parameter for the specified action is not supplied.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_INVALID_PARAMETER_VALUE,
        STSError {
            code: "InvalidParameterValue".to_string(),
            description: "An invalid or out-of-range value was supplied for the input parameter.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_WEB_IDENTITY_EXPIRED_TOKEN,
        STSError {
            code: "ExpiredToken".to_string(),
            description: "The web identity token that was passed is expired or is not valid. Get a new identity token from the identity provider and then retry the request.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_CLIENT_GRANTS_EXPIRED_TOKEN,
        STSError {
            code: "ExpiredToken".to_string(),
            description: "The client grants that was passed is expired or is not valid. Get a new client grants token from the identity provider and then retry the request.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_INVALID_CLIENT_GRANTS_TOKEN,
        STSError {
            code: "InvalidClientGrantsToken".to_string(),
            description: "The client grants token that was passed could not be validated by s3.lite.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_MALFORMED_POLICY_DOCUMENT,
        STSError {
            code: "MalformedPolicyDocument".to_string(),
            description: "The request was rejected because the policy document was malformed.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_INSECURE_CONNECTION,
        STSError {
            code: "InsecureConnection".to_string(),
            description: "The request was made over a plain HTTP connection. A TLS connection is required.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_INVALID_CLIENT_CERTIFICATE,
        STSError {
            code: "InvalidClientCertificate".to_string(),
            description: "The provided client certificate is invalid. Retry with a different certificate.".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_TOO_MANY_INTERMEDIATE_C_AS,
        STSError {
            code: "TooManyIntermediateCAs".to_string(),
            description: "The provided client certificate contains too many intermediate CA certificates".to_string(),
            http_status_code: 400,
        },
    );
    table.insert(
        ERR_STS_NOT_INITIALIZED,
        STSError {
            code: "STSNotInitialized".to_string(),
            description: "STS API not initialized, please try again.".to_string(),
            http_status_code: 503,
        },
    );
    table.insert(
        ERR_STSIAM_NOT_INITIALIZED,
        STSError {
            code: "STSIAMNotInitialized".to_string(),
            description: "STS IAM not initialized, please try again.".to_string(),
            http_status_code: 503,
        },
    );
    table.insert(
        ERR_STS_UPSTREAM_ERROR,
        STSError {
            code: "InternalError".to_string(),
            description: "An upstream service required for this operation failed - please try again or contact an administrator.".to_string(),
            http_status_code: 500,
        },
    );
    table.insert(
        ERR_STS_INTERNAL_ERROR,
        STSError {
            code: "InternalError".to_string(),
            description: "We encountered an internal error generating credentials, please try again.".to_string(),
            http_status_code: 500,
        },
    );
    StsErrorCodeMap(table)
});
