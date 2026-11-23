//! The helpers under test, on a `Req`.

use super::req::Req;
use s3lite_http::internal::handlers;

pub fn get_source_ip(req: &Req) -> String {
    handlers::get_source_ip(&req.view())
}
pub fn get_source_ip_raw(req: &Req) -> String {
    handlers::get_source_ip_raw(&req.view())
}
pub fn get_source_scheme(req: &Req) -> String {
    handlers::get_source_scheme(&req.view())
}
pub fn trusts_forwarded_headers(req: &Req) -> bool {
    handlers::trusts_forwarded_headers(&req.view())
}
