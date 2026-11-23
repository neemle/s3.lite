//! The head of a request as plain data: method, target, headers, host, peer address, TLS flag. It is what the policy
//! condition values and the signature checks of the admin, KMS and STS surfaces read of a request, so they need no
//! net/http-style request: the S3 front and the REST kit build it from the `http` types of their own request. The signature
//! of a request is verified by `sigv4_verify` (admin, STS) and by s3s (S3).
use super::super::*;
use crate::internal::handlers::{self, SourceTrust};
use crate::internal::http as xhttp;
use ::http::{HeaderMap, Method, Uri};
use s3lite_urlkit as url;

