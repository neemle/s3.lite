use super::*;
use crate::jwt_v4::get_signing_method;

#[test]
fn the_validation_flags_keep_their_v4_bits() {
    let flags = [
        VALIDATION_ERROR_MALFORMED,
        VALIDATION_ERROR_UNVERIFIABLE,
        VALIDATION_ERROR_SIGNATURE_INVALID,
        VALIDATION_ERROR_AUDIENCE,
        VALIDATION_ERROR_EXPIRED,
        VALIDATION_ERROR_ISSUED_AT,
        VALIDATION_ERROR_ISSUER,
        VALIDATION_ERROR_NOT_VALID_YET,
        VALIDATION_ERROR_ID,
        VALIDATION_ERROR_CLAIMS_INVALID,
    ];
    for (index, flag) in flags.iter().enumerate() {
        assert_eq!(*flag, 1 << index, "flag number {index} keeps its v4 bit");
    }
}

#[test]
fn the_package_level_errors_carry_the_message_of_their_reference_original() {
    assert_eq!(ERR_INVALID_KEY.to_string(), "key is invalid");
    assert_eq!(ERR_INVALID_KEY_TYPE.to_string(), "key is of invalid type");
    assert_eq!(ERR_HASH_UNAVAILABLE.to_string(), "the requested hash function is unavailable");
    assert_eq!(ERR_SIGNATURE_INVALID.to_string(), "signature is invalid");
    assert_eq!(ERR_ECDSA_VERIFICATION.to_string(), "crypto/ecdsa: verification error");
    assert_eq!(ERR_ED25519_VERIFICATION.to_string(), "ed25519: verification error");
}

#[test]
fn each_digest_info_is_the_der_prefix_of_its_own_hash() {
    let infos = [
        (DIGEST_INFO_SHA256.as_slice(), 32usize),
        (DIGEST_INFO_SHA384.as_slice(), 48),
        (DIGEST_INFO_SHA512.as_slice(), 64),
        (DIGEST_INFO_SHA3_256.as_slice(), 32),
        (DIGEST_INFO_SHA3_384.as_slice(), 48),
        (DIGEST_INFO_SHA3_512.as_slice(), 64),
    ];
    let mut seen: Vec<&[u8]> = Vec::new();
    for (prefix, digest_len) in infos {
        assert_eq!(prefix.len(), 19, "a DigestInfo prefix is one SEQUENCE of 19 bytes");
        assert_eq!(prefix[0], 0x30, "the prefix opens a SEQUENCE");
        assert_eq!(prefix[17], 0x04, "the digest itself arrives as an OCTET STRING");
        assert_eq!(prefix[18] as usize, digest_len, "the octet string announces the digest length");
        assert!(!seen.contains(&prefix), "two hashes would share a prefix");
        seen.push(prefix);
    }
}

#[test]
fn every_algorithm_of_the_registry_is_reachable_by_its_name() {
    for alg in ["HS256", "HS384", "HS512", "RS256", "RS384", "RS512", "ES256", "ES384", "ES512", "EdDSA"] {
        let method = get_signing_method(alg).unwrap_or_else(|| panic!("{alg} is registered by default"));
        assert_eq!(method.alg(), alg, "the factory builds the method it is named for");
    }
    assert!(get_signing_method("PS256").is_none(), "the PSS family is not part of this port");
    assert!(get_signing_method("").is_none(), "an empty alg names nothing");
}
