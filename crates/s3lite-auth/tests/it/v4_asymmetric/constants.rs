use s3lite_auth::jwt_v4 as jwt;
use crate::common::b64;
use crate::keys::{ec_private, ec_public, ec_xy, ed_sk, p256_sk, p384_sk, rsa_a, rsa_b};
use s3lite_auth::jwt_v4::{EcdsaPublicKey, PublicKey, SigningMethod, crypto};
use std::any::Any;
use std::sync::Arc;

pub(super) const SIGNING: &str = "eyJhbGciOiJ4In0.eyJzdWIiOiJ4In0";
