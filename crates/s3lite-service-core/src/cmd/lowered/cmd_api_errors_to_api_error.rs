//! Items lowered out of `cmd/api_errors/part_05_to_api_error` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::vendor::active;
use s3lite_kernel::domain::kernel::vendor_ident::error_code;
use s3lite_types::cmd::InvalidArgument;
use s3lite_types::reloc::api_errors::APIError;
use crate::cmd::BatchReplicationJobError;
use s3lite_types::reloc::api_errors::ERROR_CODES;
use s3lite_types::reloc::api_errors::ERR_INVALID_OBJECT_NAME;
use s3lite_types::reloc::api_errors::ERR_INVALID_RANGE;
use s3lite_types::reloc::api_errors::ERR_INVALID_REQUEST;
use s3lite_types::reloc::api_errors::ERR_MALFORMED_XML;
use anyhow::Error;
use s3lite_types::cmd::InvalidRange;
use s3lite_types::cmd::MultipartChecksumError;
use s3lite_types::reloc::api_errors::http_status;
use crate::cmd::internal_log_if;
use crate::cmd::to_api_error_code;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_bucket_rules::internal::bucket::versioning;
use s3lite_crypto::internal::crypto;
use s3lite_hash::internal::hash;
use s3lite_crypto::internal::kms;
use crate::internal::logger;
use s3lite_s3client as s3c;
use s3lite_s3client::pkg::tags;
use s3lite_policy::domain::policy;
use s3lite_ctx::Ctx;
use s3lite_xmlio as xml;
use s3lite_urlkit as url;

// isRangeError reports whether err carries an integer that does not fit its type (Go strconv.ErrRange).
pub fn is_range_error(err: &Error) -> bool {
    use std::num::IntErrorKind::{NegOverflow, PosOverflow};
    err.chain()
        .filter_map(|cause| cause.downcast_ref::<std::num::ParseIntError>())
        .any(|parse_error| matches!(parse_error.kind(), PosOverflow | NegOverflow))
}

// A 400 answer with the given S3 error code.
pub fn bad_request(code: impl Into<String>, description: String) -> APIError {
    APIError { code: code.into(), description, http_status_code: http_status(::http::StatusCode::BAD_REQUEST), ..Default::default() }
}

// The answer for a malformed XML document: the table's MalformedXML entry plus the parser's message.
pub fn malformed_xml(cause: &dyn std::fmt::Display) -> APIError {
    APIError {
        code: "MalformedXML".to_string(),
        description: format!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, cause),
        http_status_code: ERROR_CODES[&ERR_MALFORMED_XML].http_status_code,
        ..Default::default()
    }
}

// The answer for an error that reached the client as a remote server's error response.
pub fn remote_error_response(response: &s3c::ErrorResponse) -> APIError {
    if response.message.contains("KMS is not configured") {
        return APIError {
            code: "NotImplemented".to_string(),
            description: response.message.clone(),
            http_status_code: http_status(::http::StatusCode::NOT_IMPLEMENTED),
            ..Default::default()
        };
    }
    APIError { code: response.code.clone(), description: response.message.clone(), http_status_code: response.status_code, ..Default::default() }
}

// Translates an error that the code table maps to InternalError: the first interpreter that recognises the error's type
// decides the answer.
pub const INTERNAL_ERROR_INTERPRETERS: &[fn(&Error) -> Option<APIError>] = &[
    |err| {
        s3lite_errkit::find::<_, kms::Error>(err).map(|kms_error| APIError {
            code: kms_error.api_code.to_string(),
            description: kms_error.err.to_string(),
            http_status_code: kms_error.code,
            ..Default::default()
        })
    },
    |err| {
        s3lite_errkit::find::<_, BatchReplicationJobError>(err).map(|job_error| APIError {
            description: job_error.description.clone(),
            code: job_error.code.clone(),
            http_status_code: job_error.http_status_code as i32,
            ..Default::default()
        })
    },
    |err| {
        s3lite_errkit::find::<_, InvalidRange>(err).map(|range_error| APIError {
            code: "InvalidRange".to_string(),
            description: range_error.to_string(),
            http_status_code: ERROR_CODES[&ERR_INVALID_RANGE].http_status_code,
            object_size: range_error.resource_size.to_string(),
            range_requested: format!("{}-{}", range_error.offset_begin, range_error.offset_end),
        })
    },
    |err| {
        s3lite_errkit::find::<_, InvalidArgument>(err).map(|argument_error| APIError {
            code: "InvalidArgument".to_string(),
            description: argument_error.to_string(),
            http_status_code: ERROR_CODES[&ERR_INVALID_REQUEST].http_status_code,
            ..Default::default()
        })
    },
    |err| s3lite_errkit::find::<_, xml::SyntaxError>(err).map(|syntax_error| malformed_xml(syntax_error)),
    // documents parsed straight through the serde layer (quick-xml) carry no xml::SyntaxError; they are what
    // Go reports as *xml.SyntaxError / unmarshal errors: MalformedXML (400), not InternalError.
    |err| s3lite_errkit::find::<_, quick_xml::DeError>(err).map(|decode_error| malformed_xml(decode_error)),
    |err| {
        s3lite_errkit::find::<_, url::EscapeError>(err).map(|escape_error| {
            let description = format!("{} ({})", ERROR_CODES[&ERR_INVALID_OBJECT_NAME].description, escape_error);
            bad_request(error_code("InvalidObjectName"), description)
        })
    },
    |err| {
        s3lite_errkit::find::<_, versioning::Error>(err).map(|versioning_error| {
            bad_request("IllegalVersioningConfigurationException", format!("Versioning configuration specified in the request is invalid. ({})", versioning_error))
        })
    },
    |err| s3lite_errkit::find::<_, lifecycle::Error>(err).map(|lifecycle_error| bad_request("InvalidArgument", lifecycle_error.to_string())),
    |err| s3lite_errkit::find::<_, replication::Error>(err).map(|replication_error| bad_request("MalformedXML", replication_error.to_string())),
    |err| s3lite_errkit::find::<_, tags::Error>(err).map(|tags_error| bad_request(tags_error.code(), tags_error.to_string())),
    |err| s3lite_errkit::find::<_, policy::Error>(err).map(|policy_error| bad_request("MalformedPolicy", policy_error.to_string())),
    |err| s3lite_errkit::find::<_, crypto::Error>(err).map(|crypto_error| bad_request(error_code("EncryptionError"), crypto_error.to_string())),
    |err| s3lite_errkit::find::<_, s3c::ErrorResponse>(err).map(remote_error_response),
    |err| is_range_error(err).then(|| bad_request("BadRequest", err.to_string())),
];

// The description of a multipart checksum failure is the error text without the sentinel's own prefix.
pub fn multipart_checksum_description(err: &Error) -> Option<String> {
    [
        MultipartChecksumError::CompleteMultipartChecksumMismatch,
        MultipartChecksumError::CompleteMultipartChecksumTypeMismatch,
        MultipartChecksumError::MissingPartChecksum,
    ]
    .into_iter()
    .find(|sentinel| s3lite_errkit::has(err, sentinel))
    .map(|sentinel| err.to_string().trim_start_matches(&format!("{}: ", sentinel)).to_string())
}

// The answer for an InternalError code: some underlying errors have a meaningful S3 answer of their own.
pub fn interpret_internal_error(api_err: &APIError, err: &Error) -> APIError {
    if let Some(interpreted) = INTERNAL_ERROR_INTERPRETERS.iter().find_map(|interpreter| interpreter(err)) {
        return interpreted;
    }
    APIError {
        code: api_err.code.clone(),
        description: format!("{}: cause({})", api_err.description, err),
        http_status_code: api_err.http_status_code,
        ..Default::default()
    }
}

// toAPIError - Converts embedded errors. Convenience
// function written to handle all cases where we have known types of
// errors returned by underlying layers.
pub fn to_api_error(ctx: &Ctx, err: impl std::borrow::Borrow<Error>) -> APIError {
    let err: &Error = std::borrow::Borrow::borrow(&err);
    // TODO(port): `if err == nil { return noError }` -- err is never nil in Rust

    let region = logger::request_info(ctx).site_region.clone();
    let mut api_err = ERROR_CODES.to_api_err_with_region(to_api_error_code(ctx, err), None, &region);
    if let Some(description) = multipart_checksum_description(err) {
        api_err.description = description;
    }
    // PutObject/UploadPart checksum mismatches name the algorithm in the
    // message, matching S3 (e.g. "The CRC32 you specified did not match the
    // calculated checksum."). Falls through to the generic table description
    // when the algorithm is unknown.
    if let Some(checksum_mismatch) = s3lite_errkit::find::<_, hash::ChecksumMismatch>(err)
        && checksum_mismatch.algorithm != "" {
            api_err.description = format!("The {} you specified did not match the calculated checksum.", checksum_mismatch.algorithm);
        }
    match api_err.code.as_str() {
        "NotImplemented" => {
            api_err = APIError {
                code: api_err.code.clone(),
                description: format!("{} ({})", api_err.description, err),
                http_status_code: api_err.http_status_code,
                ..Default::default()
            };
        }
        code if active().strip_error_prefix(code) == Some("BackendDown") => {
            api_err.description = format!("{} ({})", api_err.description, err);
        }
        "InternalError" => api_err = interpret_internal_error(&api_err, err),
        _ => {}
    }

    if api_err.code == "InternalError" {
        // Make sure to log the errors which we cannot translate
        // to a meaningful S3 API errors. This is added to aid in
        // debugging unexpected/unhandled errors.
        internal_log_if(ctx, err, &[]);
    }

    api_err
}

#[cfg(test)]
#[path = "cmd_api_errors_to_api_error_tests.rs"]
mod cmd_api_errors_to_api_error_tests;
