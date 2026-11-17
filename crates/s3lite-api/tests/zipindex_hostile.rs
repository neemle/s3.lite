//! A serialized zip index announces its entry count in a u32: the count never sizes the vector (4G entries used to
//! abort the process with "memory allocation of 240518168520 bytes failed").
use s3lite_api::cmd::s3_zip_handlers::zipindex;

#[test]
fn a_serialized_index_cannot_announce_billions_of_entries() {
    for count in [u32::MAX, 1 << 31, 1 << 24] {
        let mut b = b"SZI1".to_vec();
        b.extend_from_slice(&count.to_le_bytes());
        assert!(zipindex::DeserializeFiles(&b).is_err(), "count {count}");
        assert!(zipindex::FindSerialized(&b, "x").is_err());
    }
}

#[test]
fn a_serialized_index_still_round_trips() {
    let files = zipindex::Files(vec![
        zipindex::File { Name: "a.txt".into(), CompressedSize64: 7, UncompressedSize64: 9, Offset: 11, CRC32: 5, Method: 8, Flags: 0 },
        zipindex::File { Name: "dir/b.bin".into(), ..Default::default() },
    ]);
    let back = zipindex::DeserializeFiles(&files.Serialize().unwrap()).unwrap();
    assert_eq!(back.0.len(), 2);
    assert_eq!(back.0[0].Name, "a.txt");
    assert_eq!(back.0[1].Name, "dir/b.bin");
}

