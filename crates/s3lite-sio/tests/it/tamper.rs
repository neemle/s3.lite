//! Negative paths of decryption: tampering, reordering, truncation, trailing data, wrong keys.
use crate::common::{PKG, Src, V10, V20, cfg, data, io_root, key, open, open_cfg, root, seal};
use s3lite_sio::{
    AES_GCM, Config, DareReader, ERR_PACKAGE_OUT_OF_ORDER, ERR_PAYLOAD_TOO_SHORT,
    ERR_UNEXPECTED_DATA, ERR_UNEXPECTED_EOF, ERR_UNSUPPORTED_CIPHER, ERR_UNSUPPORTED_VERSION,
    NOT_AUTHENTIC, SioError, decrypt_buffer, decrypt_reader,
};

fn v2(n: usize) -> Vec<u8> {
    seal(cfg(V20, AES_GCM), &data(n))
}

fn v1(n: usize) -> Vec<u8> {
    seal(cfg(V10, AES_GCM), &data(n))
}

fn fails_with(ct: &[u8], want: SioError) {
    let error = open(ct).expect_err("tampered data must not decrypt");
    assert_eq!(root(&error), want);
}

fn flipped(mut ct: Vec<u8>, at: usize, mask: u8) -> Vec<u8> {
    ct[at] ^= mask;
    ct
}

#[test]
fn a_flipped_ciphertext_or_tag_bit_is_not_authentic() {
    for ct in [v2(1000), v1(1000)] {
        for at in [16, 100, ct.len() - 1] {
            fails_with(&flipped(ct.clone(), at, 1), NOT_AUTHENTIC);
        }
    }
}

#[test]
fn a_changed_header_is_not_authentic_or_rejected() {
    let ct = v2(1000);
    fails_with(&flipped(ct.clone(), 2, 1), NOT_AUTHENTIC); // payload length is authenticated additional data
    fails_with(&flipped(ct.clone(), 9, 1), NOT_AUTHENTIC); // nonce part of the header
    fails_with(&flipped(ct.clone(), 0, 0x10), ERR_UNSUPPORTED_VERSION);
    fails_with(&flipped(ct, 0, 0x01), ERR_UNSUPPORTED_VERSION);
}

#[test]
fn unknown_cipher_ids_are_rejected_before_any_decryption() {
    for id in [2u8, 0x7f, 0xff] {
        let mut ct = v2(1000);
        ct[1] = id;
        fails_with(&ct, ERR_UNSUPPORTED_CIPHER);
    }
}

#[test]
fn a_wrong_key_is_not_authentic() {
    for ct in [v2(10), v1(10)] {
        let mut config = open_cfg();
        config.key[31] ^= 1;
        let error = decrypt_buffer(Vec::new(), &ct, config).unwrap_err();
        assert_eq!(root(&error), NOT_AUTHENTIC);
    }
}

#[test]
fn the_version_range_of_the_config_is_enforced() {
    let (old, new) = (v1(10), v2(10));
    let only = |min: u8, max: u8| Config { key: key(), min_version: min, max_version: max, ..Default::default() };
    for (ct, config) in [(&old, only(V20, V20)), (&new, only(V10, V10))] {
        let error = decrypt_buffer(Vec::new(), ct, config).unwrap_err();
        assert_eq!(root(&error), ERR_UNSUPPORTED_VERSION);
    }
    assert_eq!(decrypt_buffer(Vec::new(), &old, only(V10, V10)).unwrap(), data(10));
    assert_eq!(decrypt_buffer(Vec::new(), &new, only(V20, V20)).unwrap(), data(10));
}

#[test]
fn a_different_first_sequence_number_is_not_authentic_for_v2_and_out_of_order_for_v1() {
    let mut config = open_cfg();
    config.sequence_number = 3;
    let error = decrypt_buffer(Vec::new(), v2(10), config.clone()).unwrap_err();
    assert_eq!(root(&error), NOT_AUTHENTIC);
    let error = decrypt_buffer(Vec::new(), v1(10), config).unwrap_err();
    assert_eq!(root(&error), ERR_PACKAGE_OUT_OF_ORDER);
}

#[test]
fn swapped_packages_are_detected() {
    for (ct, want) in [(v2(150000), NOT_AUTHENTIC), (v1(150000), ERR_PACKAGE_OUT_OF_ORDER)] {
        let (pkg, double_pkg) = (PKG, 2 * PKG);
        let mut packages = [ct[..pkg].to_vec(), ct[pkg..double_pkg].to_vec(), ct[double_pkg..].to_vec()];
        packages.swap(0, 1);
        fails_with(&packages.concat(), want);
    }
}

#[test]
fn a_package_of_another_stream_is_out_of_order() {
    let test_seal = seal(cfg(V20, AES_GCM), &data(150000));
    let mut config = cfg(V20, AES_GCM);
    config.nonce = Some([9; 12]);
    let second_seal = seal(config, &data(150000));
    let spliced = [&test_seal[..PKG], &second_seal[PKG..2 * PKG], &test_seal[2 * PKG..]].concat();
    fails_with(&spliced, ERR_PACKAGE_OUT_OF_ORDER);
}

#[test]
fn a_duplicated_package_is_detected() {
    let ct = v2(150000);
    let dup = [&ct[..PKG], &ct[..PKG], &ct[PKG..]].concat();
    fails_with(&dup, NOT_AUTHENTIC);
}

#[test]
fn truncation_of_a_v2_stream_is_unexpected_eof() {
    let ct = v2(150000);
    for cut in [1, 15, 16, 40, PKG - 1, PKG, PKG + 10, 2 * PKG, ct.len() - 1] {
        let err = open(&ct[..cut]).expect_err("truncated stream");
        assert_eq!(root(&err), ERR_UNEXPECTED_EOF, "cut at {cut}");
        let io = err.downcast_ref::<std::io::Error>().unwrap();
        assert_eq!(io.kind(), std::io::ErrorKind::UnexpectedEof);
    }
}

#[test]
fn v1_cannot_detect_truncation_at_a_package_boundary() {
    // DARE 1.0 has no final marker: a stream cut exactly between packages is a valid shorter stream.
    let ct = v1(150000);
    assert_eq!(open(&ct[..PKG]).unwrap(), data(150000)[..65536]);
    assert_eq!(root(&open(&ct[..PKG + 5]).unwrap_err()), ERR_UNEXPECTED_EOF);
}

#[test]
fn data_after_the_final_package_is_rejected() {
    let ct = v2(100);
    fails_with(&[ct.clone(), vec![0]].concat(), ERR_UNEXPECTED_DATA);
    fails_with(&[ct.clone(), ct.clone()].concat(), ERR_UNEXPECTED_DATA);
    let err = open(&[ct, vec![0]].concat()).unwrap_err();
    assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::InvalidData);
}

#[test]
fn a_short_package_without_the_final_flag_is_rejected() {
    let mut ct = v2(100);
    ct[4] &= 0x7f; // clear the final flag of a package that is not full
    fails_with(&ct, ERR_PAYLOAD_TOO_SHORT);
}

#[test]
fn clearing_the_final_flag_of_a_full_stream_is_detected() {
    let mut ct = v2(65536);
    ct[4] &= 0x7f;
    fails_with(&ct, NOT_AUTHENTIC);
}

#[test]
fn setting_the_final_flag_on_a_middle_package_is_detected() {
    let mut ct = v2(150000);
    ct[4] |= 0x80;
    fails_with(&ct, NOT_AUTHENTIC);
}

#[test]
fn errors_are_sticky_for_readers() {
    use std::io::Read;
    let ct = flipped(v2(1000), 20, 1);
    let mut test_decrypt_reader: DareReader<Src> = decrypt_reader(Src::new(&ct), open_cfg()).unwrap();
    let mut buffer = [0u8; 64];
    for _ in 0..3 {
        let error = test_decrypt_reader.read(&mut buffer).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(io_root(&error), NOT_AUTHENTIC);
    }
}

#[test]
fn nothing_of_a_failing_package_is_released() {
    use std::io::Read;
    // two good packages followed by a corrupted one: the plaintext of the first two arrives, then the error
    let mut ct = v2(65536 * 2 + 5);
    let last = ct.len() - 1;
    ct[last] ^= 1;
    let mut test_decrypt_reader: DareReader<Src> = decrypt_reader(Src::new(&ct), open_cfg()).unwrap();
    let mut got = Vec::new();
    let error = test_decrypt_reader.read_to_end(&mut got).unwrap_err();
    assert_eq!(io_root(&error), NOT_AUTHENTIC);
    assert_eq!(got, data(65536 * 2));
}
