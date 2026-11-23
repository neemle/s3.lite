//! `jwt_v4`: RSA (PKCS#1 v1.5), ECDSA (P-256/384/521) and EdDSA signing methods, checked against the RustCrypto
//! high level APIs as independent implementations.

mod constants;
mod rsa_ecdsa;
mod ecdsa_eddsa;

use constants::{SIGNING};
use rsa_ecdsa::{method};
