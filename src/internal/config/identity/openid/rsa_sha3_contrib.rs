//! PORT OF go-src/internal/config/identity/openid/rsa-sha3_contrib.go (51 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::jwt_v4 as jwt; // github.com/golang-jwt/jwt/v4

// Needed for SHA3 to work - See: https://golang.org/src/crypto/crypto.go?s=1034:1288
// (golang.org/x/crypto/sha3 -> sha3 crate)

// Specific instances for RS256 and company
pub static SigningMethodRS3256: once_cell::sync::OnceCell<Arc<jwt::SigningMethodRSA>> = once_cell::sync::OnceCell::new();
pub static SigningMethodRS3384: once_cell::sync::OnceCell<Arc<jwt::SigningMethodRSA>> = once_cell::sync::OnceCell::new();
pub static SigningMethodRS3512: once_cell::sync::OnceCell<Arc<jwt::SigningMethodRSA>> = once_cell::sync::OnceCell::new();

// TODO(port): call at startup (Go init())
pub fn init() {
    // RS3256
    let m = Arc::new(jwt::SigningMethodRSA { Name: "RS3256".to_string(), Hash: jwt::crypto::SHA3_256 });
    let _ = SigningMethodRS3256.set(m.clone()); // Go ignores the returned error
    let m2 = m.clone();
    jwt::RegisterSigningMethod(&m.Alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));

    // RS3384
    let m = Arc::new(jwt::SigningMethodRSA { Name: "RS3384".to_string(), Hash: jwt::crypto::SHA3_384 });
    let _ = SigningMethodRS3384.set(m.clone()); // Go ignores the returned error
    let m2 = m.clone();
    jwt::RegisterSigningMethod(&m.Alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));

    // RS3512
    let m = Arc::new(jwt::SigningMethodRSA { Name: "RS3512".to_string(), Hash: jwt::crypto::SHA3_512 });
    let _ = SigningMethodRS3512.set(m.clone()); // Go ignores the returned error
    let m2 = m.clone();
    jwt::RegisterSigningMethod(&m.Alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));
}
