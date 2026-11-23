use std::ops::{Deref, DerefMut};
use crate::cmd::endpoint::Endpoint;

// Endpoints - list of same type of endpoint.
#[derive(Clone, Default)]
pub struct Endpoints(pub Vec<Endpoint>);

impl Deref for Endpoints {
    type Target = Vec<Endpoint>;
    fn deref(&self) -> &Vec<Endpoint> {
        &self.0
    }
}

impl DerefMut for Endpoints {
    fn deref_mut(&mut self) -> &mut Vec<Endpoint> {
        &mut self.0
    }
}

impl Endpoints {
// HTTPS - returns true if secure for URLEndpointType.
    pub fn https(&self) -> bool {
        self[0].https()
    }

// GetString - returns endpoint string of i-th endpoint (0-based),
    // and empty string for invalid indexes.
    pub fn get_string(&self, i: i64) -> String {
        if i < 0 || i >= self.len() as i64 {
            return String::new();
        }
        self[i as usize].string()
    }
}
