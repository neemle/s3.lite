//! Root facade of the gostd `vendor::jwtgo` shim: the signature verification of JWKS keys stays on this side because
//! `crypto_PublicKey` belongs to `internal::config::identity::openid` (trait here is the gostd one, the type is local).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use sha2::{Digest, Sha256, Sha384, Sha512};

pub use s3lite_gostd::vendor::jwtgo::*;

impl VerifyKey for crate::internal::config::identity::openid::crypto_PublicKey {
    fn verifySignature(&self, alg: &str, signingString: &str, signature: &str) -> Result<()> {
        use crate::internal::config::identity::openid::crypto_PublicKey as K;
        let sig = DecodeSegment(signature)?;
        match self {
            K::Rsa { N, E } => {
                if !(alg.starts_with("RS") || alg.starts_with("PS")) || alg.len() != 5 {
                    return Err(ErrInvalidKeyType());
                }
                let n = rsa::BigUint::from_bytes_be(&N.to_bytes_be());
                let e = rsa::BigUint::from(*E as u64);
                let pk = rsa::RsaPublicKey::new(n, e).map_err(|_| ErrInvalidKey())?;
                let msg = signingString.as_bytes();
                let res = match alg {
                    "RS256" => pk.verify(rsa::Pkcs1v15Sign::new::<Sha256>(), &Sha256::digest(msg), &sig),
                    "RS384" => pk.verify(rsa::Pkcs1v15Sign::new::<Sha384>(), &Sha384::digest(msg), &sig),
                    "RS512" => pk.verify(rsa::Pkcs1v15Sign::new::<Sha512>(), &Sha512::digest(msg), &sig),
                    "PS256" => pk.verify(rsa::Pss::new::<Sha256>(), &Sha256::digest(msg), &sig),
                    "PS384" => pk.verify(rsa::Pss::new::<Sha384>(), &Sha384::digest(msg), &sig),
                    "PS512" => pk.verify(rsa::Pss::new::<Sha512>(), &Sha512::digest(msg), &sig),
                    // TODO(port): s3.lite's SHA3 variants (RS3256, RS3384, RS3512)
                    other => bail!("signing method {} is unavailable", other),
                };
                res.map_err(|_| ErrSignatureInvalid())
            }
            K::Ecdsa { .. } => {
                // TODO(port): ECDSA (ES256/ES384/ES512) verification needs p256/p384/p521 crates.
                bail!("jwt: ECDSA signature verification is not implemented ({})", alg)
            }
            K::Ed25519(_) => {
                // TODO(port): EdDSA verification needs ed25519-dalek.
                bail!("jwt: EdDSA signature verification is not implemented ({})", alg)
            }
        }
    }
}
