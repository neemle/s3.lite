//! Rejected internode/request credentials. The Display texts travel in peer answers and are mapped back by the clients
//! (`toStorageErr` of `s3lite-rpc-client`), so they are part of the wire contract.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum AuthTokenError {
    #[error("The access key ID you provided does not exist in our records")]
    InvalidAccessKeyID,
    #[error("The access key you provided is disabled")]
    AccessKeyDisabled,
    #[error("Authentication failed, check your access credentials")]
    Authentication,
    #[error("JWT token missing")]
    NoAuthToken,
    #[error("Skewed authentication date/time")]
    SkewedAuthTime,
    #[error("Malformed authentication input")]
    MalformedAuth,
}

impl s3lite_errkit::WireCode for AuthTokenError {
    const ALL: &'static [AuthTokenError] = &[
        AuthTokenError::InvalidAccessKeyID,
        AuthTokenError::AccessKeyDisabled,
        AuthTokenError::Authentication,
        AuthTokenError::NoAuthToken,
        AuthTokenError::SkewedAuthTime,
        AuthTokenError::MalformedAuth,
    ];
}

s3lite_gostd::typed_error_copy!(AuthTokenError);
