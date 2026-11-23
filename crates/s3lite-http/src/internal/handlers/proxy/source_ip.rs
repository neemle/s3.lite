use crate::internal::handlers::proxy::SourceReq;
use crate::internal::handlers::proxy::get_source_ip_raw;

// GetSourceIP retrieves the IP from the request headers
// and falls back to r.RemoteAddr when necessary.
pub fn get_source_ip(source_request: &SourceReq<'_>) -> String {
    let address = get_source_ip_raw(source_request);
    if address.contains(':') {
        return format!("[{}]", address);
    }
    address
}
