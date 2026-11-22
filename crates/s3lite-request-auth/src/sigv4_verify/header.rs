//! A request signed in its `Authorization` header (SigV4): the check of the header, the scope, the signed headers, the date and
//! the signature, over the head of the request as plain data.
use super::Verdict;
use super::credentials::check_key_valid;
use super::region::region_matches;
use s3lite_auth::auth;
use s3lite_ctx::Ctx;
use s3lite_urlkit as url;
use s3s_sigv4::{AmzDate, AuthorizationV4, CredentialV4, ParseAuthorizationError};
use sha2::{Digest, Sha256};
use std::time::UNIX_EPOCH;
use subtle::ConstantTimeEq;














