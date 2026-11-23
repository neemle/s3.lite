use s3lite_urlkit as url;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::set;
use crate::internal::config;
use crate::pkg::ellipses;
use anyhow::anyhow;
use crate::cmd::endpoint::{EndpointCtx, EndpointServerPools, PoolEndpoints, create_pool_endpoints};
use crate::cmd::setup_type::SetupType;
use crate::reloc::layout::{DisksLayout, PoolDisksLayout, ServerCtxt};

// Endpoint set represents parsed ellipses values, also provides
// methods to get the sets of endpoints.
#[derive(Debug, Clone, Default)]
pub(crate) struct EndpointSet {
    pub arg_patterns: Vec<ellipses::ArgPattern>,
    pub endpoints: Vec<String>,    // Endpoints saved from previous GetEndpoints().
    pub set_indexes: Vec<Vec<u64>>, // All the sets.
}

impl EndpointSet {
// Returns all the expanded endpoints, each argument is expanded separately.
    pub(crate) fn get_endpoints(&mut self) -> Vec<String> {
        let mut endpoints: Vec<String> = Vec::new();
        if self.endpoints.len() != 0 {
            return self.endpoints.clone();
        }
        for arg_pattern in self.arg_patterns.iter() {
            for lbls in arg_pattern.expand() {
                endpoints.push(lbls.join(""));
            }
        }
        self.endpoints = endpoints.clone();
        endpoints
    }

// Get returns the sets representation of the endpoints
    // this function also intelligently decides on what will
    // be the right set size etc.
    pub fn get_value(&self) -> Vec<Vec<String>> {
        // Go: value receiver, so getEndpoints() caches into a copy only.
        let mut endpoint_set = self.clone();
        let mut sets: Vec<Vec<String>> = Vec::new();
        let mut k: u64 = 0;
        let endpoints = endpoint_set.get_endpoints();
        for i in 0..endpoint_set.set_indexes.len() {
            for j in 0..endpoint_set.set_indexes[i].len() {
                sets.push(endpoints[k as usize..(endpoint_set.set_indexes[i][j] + k) as usize].to_vec());
                k = endpoint_set.set_indexes[i][j] + k;
            }
        }

        sets
    }
}
