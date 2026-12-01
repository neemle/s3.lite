use super::*;

#[test]
fn every_hash_the_jwt_family_names_produces_a_digest_of_its_own_size() {
    let data = b"header.payload";
    assert_eq!(SHA256.sum(data).len(), 32);
    assert_eq!(SHA384.sum(data).len(), 48);
    assert_eq!(SHA512.sum(data).len(), 64);
    assert_eq!(SHA3_256.sum(data).len(), 32);
    assert_eq!(SHA3_384.sum(data).len(), 48);
    assert_eq!(SHA3_512.sum(data).len(), 64);

    for (hash, size) in [(SHA256, 32), (SHA384, 48), (SHA512, 64), (SHA3_256, 32), (SHA3_384, 48), (SHA3_512, 64)] {
        assert_eq!(hash.sum(b"").len(), size, "the empty input is hashed like any other");
        assert_eq!(hash.sum(data), hash.sum(data), "{hash:?} is a function");
    }
}

#[test]
fn the_sha2_hashes_answer_with_their_known_digests() {
    assert_eq!(hex::encode(SHA256.sum(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(hex::encode(SHA384.sum(b"abc")), "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7");
    assert_eq!(hex::encode(SHA512.sum(b"abc")), "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");
}

#[test]
fn sha3_is_a_different_function_even_where_the_lengths_agree() {
    assert_eq!(hex::encode(SHA3_256.sum(b"abc")), "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532");
    assert_ne!(SHA256.sum(b"abc"), SHA3_256.sum(b"abc"));
    assert_ne!(SHA384, SHA3_384);
    assert_eq!(SHA3_256, Hash::Sha3_256);
}