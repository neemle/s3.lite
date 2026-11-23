use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};

// ---------------------------------------------------------------------------------------------
// Keys

/// IntoKey converts the commonly used key spellings into the boxed form `Token::SignedString` consumes.
pub trait IntoKey {
    fn into_key(self) -> Box<dyn Any + Send + Sync>;
}

impl IntoKey for &[u8] {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self.to_vec())
    }
}

impl IntoKey for &Vec<u8> {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self.clone())
    }
}

impl IntoKey for Vec<u8> {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self)
    }
}

impl IntoKey for &str {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self.as_bytes().to_vec())
    }
}

impl IntoKey for String {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self.into_bytes())
    }
}

impl IntoKey for &String {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self.as_bytes().to_vec())
    }
}

impl<const N: usize> IntoKey for &[u8; N] {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self.to_vec())
    }
}

impl IntoKey for rsa::RsaPrivateKey {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self)
    }
}

impl IntoKey for rsa::RsaPublicKey {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        Box::new(self)
    }
}

impl IntoKey for Box<dyn Any + Send + Sync> {
    fn into_key(self) -> Box<dyn Any + Send + Sync> {
        self
    }
}
