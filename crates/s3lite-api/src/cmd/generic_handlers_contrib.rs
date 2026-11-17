//! PORT OF go-src/cmd/generic-handlers_contrib.go (32 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::net_http as http;

// guessIsLoginSTSReq - returns true if incoming request is Login STS user
pub fn guessIsLoginSTSReq(req: Option<&http::Request>) -> bool {
    let req = match req {
        None => return false,
        Some(r) => r,
    };
    req.URL.Path.starts_with(loginPathPrefix)
        || (req.Method == http::MethodPost && req.URL.Path == SlashSeparator
            && getRequestAuthType(&mut req.clone()) == authTypeSTS)
}
