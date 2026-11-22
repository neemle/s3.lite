//! How a request authenticates (the values of the `authType` and `signatureversion` condition keys of the bucket policy):
//! the type of the authorization of a request given as plain parts. The signatures themselves are verified by s3s (the S3
//! surface) and by `sigv4_verify` (admin and STS).
use super::super::*;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;




