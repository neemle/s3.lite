use s3lite_msgp as msgp;
use crate::cmd::xl_storage_format_v2::{DELETE_TYPE, OBJECT_TYPE, XlMetaDataDirDecoder, XlMetaDataDirDecoderObjectV2, XlMetaV2Object, XlMetaV2Version};
use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, SECOND_DIR, meta_of, object, request, version_bytes};

#[test]
fn the_shallow_decoder_reads_the_data_directory_of_an_object_and_nothing_else() {
    let version = XlMetaV2Version { type_: OBJECT_TYPE, object_v2: Some(Box::new(XlMetaV2Object { data_dir: version_bytes(FIRST_DIR), ..Default::default() })), ..Default::default() };
    let bytes = version.encode_msg(Vec::new());
    let mut decoder = XlMetaDataDirDecoder::default();
    assert!(decoder.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(decoder.object_v2.as_ref().unwrap().data_dir, version_bytes(FIRST_DIR));
    for length in 0..bytes.len() {
        assert!(XlMetaDataDirDecoder::default().unmarshal_msg(&bytes[..length]).is_err(), "{length} bytes");
    }

    // A version that holds no object clears what the decoder held.
    let marker = XlMetaV2Version { type_: DELETE_TYPE, ..Default::default() }.encode_msg(Vec::new());
    decoder.unmarshal_msg(&marker).unwrap();
    assert!(decoder.object_v2.is_none());

    // An explicit nil, and fields it does not know.
    let mut nil = msgp::append_map_header(Vec::new(), 1);
    nil = msgp::append_string(nil, "V2Obj");
    nil = msgp::append_nil(nil);
    decoder.object_v2 = Some(XlMetaDataDirDecoderObjectV2::default());
    decoder.unmarshal_msg(&nil).unwrap();
    assert!(decoder.object_v2.is_none());

    let mut with_unknown = msgp::append_map_header(Vec::new(), 2);
    with_unknown = msgp::append_string(with_unknown, "zz");
    with_unknown = msgp::append_uint(with_unknown, 1);
    with_unknown = msgp::append_string(with_unknown, "V2Obj");
    with_unknown = msgp::append_map_header(with_unknown, 2);
    with_unknown = msgp::append_string(with_unknown, "ID");
    with_unknown = msgp::append_bytes(with_unknown, &[7; 16]);
    with_unknown = msgp::append_string(with_unknown, "DDir");
    with_unknown = msgp::append_bytes(with_unknown, &version_bytes(SECOND_DIR));
    let mut decoder = XlMetaDataDirDecoder::default();
    decoder.unmarshal_msg(&with_unknown).unwrap();
    assert_eq!(decoder.object_v2.unwrap().data_dir, version_bytes(SECOND_DIR));
}

#[test]
fn the_shallow_decoder_refuses_what_is_cut_inside_a_field() {
    let decode = |bytes: &[u8]| XlMetaDataDirDecoder::default().unmarshal_msg(bytes).is_err();
    let mut not_a_key = msgp::append_map_header(Vec::new(), 1);
    not_a_key.extend_from_slice(&[1, 1]);
    assert!(decode(&not_a_key));
    let mut cut_unknown = msgp::append_map_header(Vec::new(), 1);
    cut_unknown = msgp::append_string(cut_unknown, "zz");
    cut_unknown.push(0xde);
    assert!(decode(&cut_unknown));

    let object_with = |fields: &dyn Fn(Vec<u8>) -> Vec<u8>, count: u32| {
        let mut bytes = msgp::append_map_header(Vec::new(), 1);
        bytes = msgp::append_string(bytes, "V2Obj");
        bytes = msgp::append_map_header(bytes, count);
        fields(bytes)
    };
    assert!(decode(&object_with(&|bytes| [bytes, vec![1, 1]].concat(), 1)), "a key that is no text");
    assert!(decode(&object_with(&|bytes| msgp::append_string(bytes, "DDir"), 1)), "a directory with no value");
    assert!(decode(&object_with(&|bytes| [msgp::append_string(bytes, "zz"), vec![0xde]].concat(), 1)), "an unknown field with a cut value");
    let mut no_map = msgp::append_map_header(Vec::new(), 1);
    no_map = msgp::append_string(no_map, "V2Obj");
    no_map.extend_from_slice(&[1, 1]);
    assert!(decode(&no_map), "the object is no map");
}

#[test]
fn an_empty_checksum_is_no_checksum() {
    let mut stored = object(FIRST_VERSION, FIRST_DIR, 1_000);
    stored.checksum = Some(Vec::new());
    let meta = meta_of([stored]);
    assert_eq!(meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().checksum, None);
}
