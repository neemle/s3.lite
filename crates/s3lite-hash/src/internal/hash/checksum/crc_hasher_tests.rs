//! `CrcHasher`: the three CRC flavours behind the `DynDigest` interface of a checksum type.
use super::*;

fn finalize(hasher: CrcHasher) -> Vec<u8> {
    let mut buffer = vec![0u8; hasher.output_size()];
    hasher.finalize_into(&mut buffer).expect("a buffer of the right size");
    buffer
}

#[test]
fn each_flavour_digests_the_check_input_to_its_published_value() {
    let mut ieee = CrcHasher::new(CrcKind::Ieee);
    let mut castagnoli = CrcHasher::new(CrcKind::Castagnoli);
    let mut nvme = CrcHasher::new(CrcKind::Nvme);
    for hasher in [&mut ieee, &mut castagnoli, &mut nvme] {
        hasher.update(b"123456789");
    }
    assert_eq!(hex::encode(finalize(ieee)), "cbf43926", "CRC-32 (IEEE, reflected)");
    assert_eq!(hex::encode(finalize(castagnoli)), "e3069283", "CRC-32C (Castagnoli)");
    assert_eq!(hex::encode(finalize(nvme)), "ae8b14860a799888", "CRC-64/NVME");
}

#[test]
fn feeding_a_digest_in_pieces_equals_feeding_it_at_once() {
    let mut whole = CrcHasher::new(CrcKind::Nvme);
    whole.update(b"123456789");
    let mut pieces = CrcHasher::new(CrcKind::Nvme);
    for byte in b"123456789" {
        pieces.update(&[*byte]);
    }
    assert_eq!(finalize(pieces), finalize(whole), "the state carries over between updates");

    let mut ieee_pieces = CrcHasher::new(CrcKind::Ieee);
    ieee_pieces.update(b"12345");
    ieee_pieces.update(b"6789");
    let mut ieee_whole = CrcHasher::new(CrcKind::Ieee);
    ieee_whole.update(b"123456789");
    assert_eq!(finalize(ieee_pieces), finalize(ieee_whole));

    let mut cast_pieces = CrcHasher::new(CrcKind::Castagnoli);
    cast_pieces.update(b"12345");
    cast_pieces.update(b"6789");
    let mut cast_whole = CrcHasher::new(CrcKind::Castagnoli);
    cast_whole.update(b"123456789");
    assert_eq!(finalize(cast_pieces), finalize(cast_whole));
}

#[test]
fn a_buffer_of_another_size_is_refused() {
    let hasher = CrcHasher::new(CrcKind::Nvme);
    let mut too_short = [0u8; 4];
    assert!(hasher.clone().finalize_into(&mut too_short).is_err(), "8 bytes do not fit into 4");
    let hasher = CrcHasher::new(CrcKind::Ieee);
    let mut too_long = [0u8; 8];
    assert!(hasher.finalize_into(&mut too_long).is_err(), "4 bytes are not an 8 byte buffer");
}

#[test]
fn finalize_into_reset_writes_the_digest_and_clears_the_state() {
    let mut hasher = CrcHasher::new(CrcKind::Castagnoli);
    hasher.update(b"123456789");
    let mut first = [0u8; 4];
    hasher.finalize_into_reset(&mut first).expect("the right size");
    assert_eq!(first, [0xe3, 0x06, 0x92, 0x83]);
    let mut second = [0u8; 4];
    hasher.finalize_into_reset(&mut second).expect("the right size");
    assert_eq!(second, [0u8; 4], "the state was reset to the empty digest");
}

#[test]
fn reset_clears_and_box_clone_carries_the_state() {
    let mut hasher = CrcHasher::new(CrcKind::Ieee);
    hasher.update(b"123456789");
    assert_eq!(hasher.output_size(), 4);
    let cloned = hasher.box_clone();
    assert_eq!(cloned.finalize().to_vec(), vec![0xcb, 0xf4, 0x39, 0x26], "the clone digests what the original saw");

    let mut hasher = CrcHasher::new(CrcKind::Nvme);
    hasher.update(b"123456789");
    hasher.reset();
    assert_eq!(finalize(hasher), vec![0u8; 8], "reset forgets everything");
}

#[test]
fn finalize_into_reset_refuses_a_buffer_of_the_wrong_size() {
    let mut hasher = CrcHasher::new(CrcKind::Ieee);
    hasher.update(b"123456789");
    let mut too_short = [0u8; 3];
    assert!(hasher.finalize_into_reset(&mut too_short).is_err(), "four bytes do not fit into three");
    assert_eq!(finalize(hasher), vec![0xcb, 0xf4, 0x39, 0x26], "a refused reset neither writes nor clears the state");
}