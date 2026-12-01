use crate::gob::wire::constants::FIRST_USER_ID;
use crate::gob::wire::put_result::{message, put_bytes, put_int, put_uint, read_message};
use std::collections::HashMap;

#[test]
fn a_profile_map_missing_its_entry_currently_decodes_as_empty_pending_dos_184() {
    let profile = HashMap::from([("cpu".to_string(), vec![1u8, 2, 3])]);
    let mut wire = Vec::new();
    crate::gob::new_encoder(&mut wire).encode_value(&profile).unwrap();
    let mut bytes = wire.as_slice();
    let mut short = Vec::new();
    let map_definition = read_message(&mut bytes).unwrap();
    message(&mut short, &map_definition);
    let mut value = read_message(&mut bytes).unwrap();
    let entry_length = (1 + "cpu".len()) + (1 + 3);
    value.truncate(value.len() - entry_length);
    message(&mut short, &value);
    let decoded = crate::gob::new_decoder(short.as_slice()).decode_value::<HashMap<String, Vec<u8>>>();
    assert!(decoded.unwrap().is_empty());
}

#[test]
fn a_truncated_profile_map_rejects_an_unreadable_count_key_or_profile() {
    let profile = HashMap::from([("cpu".to_string(), vec![1u8, 2, 3])]);
    let mut wire = Vec::new();
    crate::gob::new_encoder(&mut wire).encode_value(&profile).unwrap();
    let definition = read_message(&mut wire.as_slice()).unwrap();

    let mut header = Vec::new();
    put_int(&mut header, FIRST_USER_ID);
    put_uint(&mut header, 0); // Singleton header.
    let missing_count = header.clone();
    put_uint(&mut header, 1);
    let mut incomplete_key = header.clone();
    incomplete_key.extend_from_slice(&[3, b'c']);
    let mut incomplete_profile = header;
    put_bytes(&mut incomplete_profile, b"cpu");
    incomplete_profile.extend_from_slice(&[3, 1]);

    for (part, payload) in [("count", missing_count), ("key", incomplete_key), ("profile", incomplete_profile)] {
        let mut short = Vec::new();
        message(&mut short, &definition);
        message(&mut short, &payload);
        let error = crate::gob::new_decoder(short.as_slice())
            .decode_value::<HashMap<String, Vec<u8>>>()
            .unwrap_err();
        assert_eq!(error.to_string(), "unexpected EOF", "truncated map {part}");
    }
}
