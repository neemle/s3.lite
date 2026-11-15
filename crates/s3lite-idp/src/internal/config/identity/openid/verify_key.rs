//! `jwtgo::VerifyKey` for a decoded JWKS key (moved here from the root facade `vendor/jwtgo.rs`: the trait is the
//! gostd one, the key type is local to this crate, so the impl is orphan-legal only next to the type).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::jwtgo::{DecodeSegment, ErrInvalidKey, ErrInvalidKeyType, ErrSignatureInvalid, VerifyKey};
use num_bigint::BigUint as Big;
use sha2::{Digest, Sha256, Sha384, Sha512};

/// RS256/384/512 and PS256/384/512 are the only algorithms the RSA key accepts.
fn isRsaAlg(alg: &str) -> bool {
    (alg.starts_with("RS") || alg.starts_with("PS")) && alg.len() == 5
}

fn rsaPublicKey(N: &Big, E: i64) -> Result<rsa::RsaPublicKey> {
    let n = rsa::BigUint::from_bytes_be(&N.to_bytes_be());
    let e = rsa::BigUint::from(E as u64);
    rsa::RsaPublicKey::new(n, e).map_err(|_| ErrInvalidKey())
}

fn verifyRsa(pk: &rsa::RsaPublicKey, alg: &str, msg: &[u8], sig: &[u8]) -> Result<()> {
    let res = match alg {
        "RS256" => pk.verify(rsa::Pkcs1v15Sign::new::<Sha256>(), &Sha256::digest(msg), sig),
        "RS384" => pk.verify(rsa::Pkcs1v15Sign::new::<Sha384>(), &Sha384::digest(msg), sig),
        "RS512" => pk.verify(rsa::Pkcs1v15Sign::new::<Sha512>(), &Sha512::digest(msg), sig),
        "PS256" => pk.verify(rsa::Pss::new::<Sha256>(), &Sha256::digest(msg), sig),
        "PS384" => pk.verify(rsa::Pss::new::<Sha384>(), &Sha384::digest(msg), sig),
        "PS512" => pk.verify(rsa::Pss::new::<Sha512>(), &Sha512::digest(msg), sig),
        other => bail!("signing method {} is unavailable", other),
    };
    res.map_err(|_| ErrSignatureInvalid())
}

impl VerifyKey for crypto_PublicKey {
    fn verifySignature(&self, alg: &str, signingString: &str, signature: &str) -> Result<()> {
        let sig = DecodeSegment(signature)?;
        match self {
            crypto_PublicKey::Rsa { N, E } => {
                if !isRsaAlg(alg) {
                    return Err(ErrInvalidKeyType());
                }
                verifyRsa(&rsaPublicKey(N, *E)?, alg, signingString.as_bytes(), &sig)
            }
            // The jwt_v4 signing methods (see `to_jwt_key`) verify ECDSA and EdDSA tokens; this legacy entry point
            // of the gostd jwtgo shim never did.
            crypto_PublicKey::Ecdsa { .. } => bail!("jwt: ECDSA signature verification is not implemented ({})", alg),
            crypto_PublicKey::Ed25519(_) => bail!("jwt: EdDSA signature verification is not implemented ({})", alg),
        }
    }
}
