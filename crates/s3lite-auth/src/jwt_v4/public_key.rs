use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::ecdsa_public_key::EcdsaPublicKey;

/// A verification key as handed to the parser by a key function (Go: `any` holding *rsa.PublicKey,
/// *ecdsa.PublicKey or ed25519.PublicKey).
#[derive(Clone, Debug)]
pub enum PublicKey {
    Rsa(rsa::RsaPublicKey),
    Ecdsa(EcdsaPublicKey),
    Ed25519(Vec<u8>),
}
