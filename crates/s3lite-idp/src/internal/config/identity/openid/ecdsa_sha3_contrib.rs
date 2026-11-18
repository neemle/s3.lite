//! PORT OF go-src/internal/config/identity/openid/ecdsa-sha3_contrib.go (50 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::jwt_v4 as jwt; // github.com/golang-jwt/jwt/v4

// Needed for SHA3 to work - See: https://golang.org/src/crypto/crypto.go?s=1034:1288
// (golang.org/x/crypto/sha3 -> sha3 crate)

// Specific instances for EC256 and company
pub static SIGNING_METHOD_ES3256: std::sync::OnceLock<Arc<jwt::SigningMethodECDSA>> = std::sync::OnceLock::new();
pub static SIGNING_METHOD_ES3384: std::sync::OnceLock<Arc<jwt::SigningMethodECDSA>> = std::sync::OnceLock::new();
pub static SIGNING_METHOD_ES3512: std::sync::OnceLock<Arc<jwt::SigningMethodECDSA>> = std::sync::OnceLock::new();

// TODO(port): call at startup (Go init())
pub fn init() {
    // ES256
    let method = Arc::new(jwt::SigningMethodECDSA { name: "ES3256".to_string(), hash: jwt::crypto::SHA3_256, key_size: 32, curve_bits: 256 });
    let _ = SIGNING_METHOD_ES3256.set(method.clone()); // Go ignores the returned error
    let m2 = method.clone();
    jwt::register_signing_method(&method.alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));

    // ES384
    let method = Arc::new(jwt::SigningMethodECDSA { name: "ES3384".to_string(), hash: jwt::crypto::SHA3_384, key_size: 48, curve_bits: 384 });
    let _ = SIGNING_METHOD_ES3384.set(method.clone()); // Go ignores the returned error
    let m2 = method.clone();
    jwt::register_signing_method(&method.alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));

    // ES512
    let method = Arc::new(jwt::SigningMethodECDSA { name: "ES3512".to_string(), hash: jwt::crypto::SHA3_512, key_size: 66, curve_bits: 521 });
    let _ = SIGNING_METHOD_ES3512.set(method.clone()); // Go ignores the returned error
    let m2 = method.clone();
    jwt::register_signing_method(&method.alg(), Box::new(move || -> Arc<dyn jwt::SigningMethod> { m2.clone() }));
}
