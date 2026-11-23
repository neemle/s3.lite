use s3lite_urlkit as url;
use crate::cmd::endpoint::env::EndpointCtx;
use crate::prelude::Result;
use crate::reloc::hostnet::is_local_host;
use std::ops::Deref;
use crate::cmd::endpoint::EndpointType;

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}

// Endpoint - any type of endpoint.
#[derive(Clone, Default, PartialEq, Eq, Hash, Debug)]
pub struct Endpoint {
    pub url: url::URL, // embedded *url.URL
    pub is_local: bool,

    pub pool_idx: i64,
    pub set_idx: i64,
    pub disk_idx: i64,
}

impl Deref for Endpoint {
    type Target = url::URL;
    fn deref(&self) -> &url::URL {
        &self.url
    }
}

impl Endpoint {
pub fn string(&self) -> String {
        if self.url.host == "" {
            return self.url.path.clone();
        }

        self.url.string()
    }

// Type - returns type of endpoint.
    pub fn type_(&self) -> EndpointType {
        if self.url.host == "" {
            return EndpointType::Path;
        }

        EndpointType::Url
    }

// HTTPS - returns true if secure for URLEndpointType.
    pub fn https(&self) -> bool {
        self.url.scheme == "https"
    }

// GridHost returns the host to be used for grid connections.
    pub fn grid_host(&self) -> String {
        format!("{}://{}", self.url.scheme, self.url.host)
    }

// UpdateIsLocal - resolves the host and updates if it is local or not.
    pub(crate) fn update_is_local(&mut self, server: &EndpointCtx) -> Result<()> {
        if self.url.host != "" {
            self.is_local = is_local_host(&self.url.hostname(), &self.url.port(), &server.srv_port)?;
        }
        Ok(())
    }

// SetPoolIndex sets a specific pool number to this node
    pub(crate) fn set_pool_index(&mut self, i: i64) {
        self.pool_idx = i;
    }

// SetSetIndex sets a specific set number to this node
    pub(crate) fn set_set_index(&mut self, i: i64) {
        self.set_idx = i;
    }

// SetDiskIndex sets a specific disk number to this node
    pub(crate) fn set_disk_index(&mut self, i: i64) {
        self.disk_idx = i;
    }
}
