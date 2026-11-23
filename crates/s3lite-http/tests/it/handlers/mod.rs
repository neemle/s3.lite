//! `handlers`: the source-address trust policy (`S3LITE_API_TRUSTED_PROXIES`), the X-Forwarded-* / Forwarded
//! parsing, and the reverse-proxy `Forwarder` against an in-process upstream.

mod policy;
mod req;
mod policy_listed;
mod host_keeps;
mod src;

use policy::{Policy};
use req::{Req};
use policy_listed::{lines, proxied, request, upstream};
