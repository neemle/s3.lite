//! PORT OF go-src/internal/config/identity/openid/ecdsa-sha3_contrib.go (50 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::jwt_v4 as jwt; // github.com/golang-jwt/jwt/v4

// Needed for SHA3 to work - See: https://golang.org/src/crypto/crypto.go?s=1034:1288
// (golang.org/x/crypto/sha3 -> sha3 crate)

// Specific instances for EC256 and company
pub static SigningMethodES3256: once_cell::sync::OnceCell<Arc<jwt::SigningMethodECDSA>> = once_cell::sync::OnceCell::new();
pub static SigningMethodES3384: once_cell::sync::OnceCell<Arc<jwt::SigningMethodECDSA>> = once_cell::sync::OnceCell::new();
pub static SigningMethodES3512: once_cell::sync::OnceCell<Arc<jwt::SigningMethodECDSA>> = once_cell::sync::OnceCell::new();

// TODO(port): call at startup (Go init())
pub fn init() {
    // ES256
    let m = Arc::new(jwt::SigningMethodECDSA { Name: "ES3256".to_string(), Hash: jwt::crypto::SHA3_256, KeySize: 32, CurveBits: 256 });
    let _ = SigningMethodES3256.set(m.clone()); // Go ignores the returned error
    let m2 = m.clone();
    jwt::RegisterSigningMethod(&m.Alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));

    // ES384
    let m = Arc::new(jwt::SigningMethodECDSA { Name: "ES3384".to_string(), Hash: jwt::crypto::SHA3_384, KeySize: 48, CurveBits: 384 });
    let _ = SigningMethodES3384.set(m.clone()); // Go ignores the returned error
    let m2 = m.clone();
    jwt::RegisterSigningMethod(&m.Alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));

    // ES512
    let m = Arc::new(jwt::SigningMethodECDSA { Name: "ES3512".to_string(), Hash: jwt::crypto::SHA3_512, KeySize: 66, CurveBits: 521 });
    let _ = SigningMethodES3512.set(m.clone()); // Go ignores the returned error
    let m2 = m.clone();
    jwt::RegisterSigningMethod(&m.Alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));
}
