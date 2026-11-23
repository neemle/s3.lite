use std::sync::Arc;
use std::ops::Deref;
use crate::domain::kernel::roundtrip::RoundTripper;
use crate::cmd::endpoint::Endpoint;

// ProxyEndpoint - endpoint used for proxy redirects
// See proxyRequest() for details.
#[derive(Clone)]
pub struct ProxyEndpoint {
    pub endpoint: Endpoint, // embedded
    pub transport: Option<Arc<dyn RoundTripper>>,
}

impl Deref for ProxyEndpoint {
    type Target = Endpoint;
    fn deref(&self) -> &Endpoint {
        &self.endpoint
    }
}
