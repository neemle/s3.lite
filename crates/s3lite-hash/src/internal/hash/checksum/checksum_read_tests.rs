//! The stored checksum stream: uvarint framing, the algorithm header, and the two readers of the persisted form.
use super::*;
use crate::internal::hash::checksum::CHECKSUM_TRAILING;

const DIGEST: [u8; 4] = [0xcb, 0xf4, 0x39, 0x26];

fn stored(kind: ChecksumType, digest: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut frame = [0u8; 10];
    let n = binary_put_uvarint(&mut frame, kind.0 as u64);
    let mut bytes = frame[..n].to_vec();
    bytes.extend_from_slice(digest);
    bytes.extend_from_slice(tail);
    bytes
}

#[test]
fn the_algorithm_name_becomes_a_checksum_type() {
    assert_eq!(checksum_string_to_type("crc32"), CHECKSUM_CRC32, "the name is matched case insensitively");
    assert_eq!(checksum_string_to_type("CRC32C"), CHECKSUM_CRC32_C);
    assert_eq!(checksum_string_to_type("Sha1"), CHECKSUM_SHA1);
    assert_eq!(checksum_string_to_type("SHA256"), CHECKSUM_SHA256);
    assert_eq!(checksum_string_to_type("crc64nvme"), CHECKSUM_CRC64_NVME);
    assert_eq!(checksum_string_to_type(""), CHECKSUM_NONE, "an empty name is no checksum");
    assert_eq!(checksum_string_to_type("MD5"), CHECKSUM_INVALID, "an unknown name is invalid");
}

#[test]
fn the_object_type_decides_which_algorithms_are_allowed() {
    assert_eq!(new_checksum_type("CRC32", "FULL_OBJECT"), CHECKSUM_CRC32 | CHECKSUM_FULL_OBJECT);
    assert_eq!(new_checksum_type("CRC32C", ""), CHECKSUM_CRC32_C, "an empty object type is composite");
    assert_eq!(new_checksum_type("CRC32C", "COMPOSITE"), CHECKSUM_CRC32_C);
    assert_eq!(new_checksum_type("SHA1", "COMPOSITE"), CHECKSUM_SHA1);
    assert_eq!(new_checksum_type("SHA256", ""), CHECKSUM_SHA256);
    assert_eq!(new_checksum_type("CRC64NVME", ""), CHECKSUM_CRC64_NVME);
    assert_eq!(new_checksum_type("CRC64NVME", "FULL_OBJECT"), CHECKSUM_CRC64_NVME, "CRC64 is always the full object");
    assert_eq!(new_checksum_type("", ""), CHECKSUM_NONE);

    assert_eq!(new_checksum_type("SHA1", "FULL_OBJECT"), CHECKSUM_INVALID, "SHA1 cannot be merged");
    assert_eq!(new_checksum_type("SHA256", "FULL_OBJECT"), CHECKSUM_INVALID);
    assert_eq!(new_checksum_type("CRC64NVME", "COMPOSITE"), CHECKSUM_INVALID, "CRC64 has no composite form");
    assert_eq!(new_checksum_type("", "FULL_OBJECT"), CHECKSUM_INVALID);
    assert_eq!(new_checksum_type("MD5", ""), CHECKSUM_INVALID);
    assert_eq!(new_checksum_type("CRC32", "SOMETHING_ELSE"), CHECKSUM_INVALID, "an unknown object type is refused");
}

#[test]
fn a_header_value_is_the_first_value_or_empty() {
    let mut headers = http::HeaderMap::new();
    headers.insert(xhttp::AMZ_CHECKSUM_CRC32, http::HeaderValue::from_static("y/Q5Jg=="));
    assert_eq!(h_get(&headers, xhttp::AMZ_CHECKSUM_CRC32), "y/Q5Jg==");
    assert_eq!(h_get(&headers, xhttp::AMZ_CHECKSUM_SHA1), String::new(), "an absent header is empty");

    headers.insert(xhttp::AMZ_CHECKSUM_SHA1, http::HeaderValue::from_bytes(&[0xff]).expect("a raw header value"));
    assert_eq!(h_get(&headers, xhttp::AMZ_CHECKSUM_SHA1), String::new(), "a value that is not visible ASCII is not read");
}

#[test]
fn the_algorithm_and_type_headers_make_one_checksum_type() {
    let mut headers = http::HeaderMap::new();
    assert_eq!(new_checksum_header(&headers), CHECKSUM_NONE, "no header is no checksum");

    headers.insert(xhttp::AMZ_CHECKSUM_ALGO, http::HeaderValue::from_static("crc64nvme"));
    headers.insert(xhttp::AMZ_CHECKSUM_TYPE, http::HeaderValue::from_static("FULL_OBJECT"));
    assert_eq!(new_checksum_header(&headers), CHECKSUM_CRC64_NVME);

    let mut headers = http::HeaderMap::new();
    headers.insert(xhttp::AMZ_CHECKSUM_ALGO, http::HeaderValue::from_static("md5"));
    assert_eq!(new_checksum_header(&headers), CHECKSUM_INVALID);
}

#[test]
fn a_uvarint_is_read_until_it_ends_or_overflows() {
    assert_eq!(binary_uvarint(&[]), (0, 0), "no byte is neither a value nor an error");
    assert_eq!(binary_uvarint(&[0x00]), (0, 1));
    assert_eq!(binary_uvarint(&[0x08]), (8, 1));
    assert_eq!(binary_uvarint(&[0xc8, 0x01]), (200, 2), "a value above 127 takes two bytes");
    assert_eq!(binary_uvarint(&[0x80, 0x80, 0x01]), (1 << 14, 3));
    assert_eq!(binary_uvarint(&[0xac, 0x02]), (300, 2));

    let largest = [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01];
    assert_eq!(binary_uvarint(&largest), (u64::MAX, 10), "ten bytes are the whole of u64");
    assert_eq!(binary_uvarint(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02]), (0, -10), "the tenth byte does not fit in 64 bits");
    assert_eq!(binary_uvarint(&[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01]), (0, -11), "an eleventh byte is an overflow");
    assert_eq!(binary_uvarint(&[0x80, 0x80]), (0, 0), "a value that never ends has no length");
}

#[test]
fn a_uvarint_is_written_as_it_is_read() {
    let mut buffer = [0u8; 10];
    assert_eq!(binary_put_uvarint(&mut buffer, 0), 1);
    assert_eq!(binary_put_uvarint(&mut buffer, 127), 1);
    assert_eq!(&buffer[..1], &[127]);
    assert_eq!(binary_put_uvarint(&mut buffer, 128), 2);
    assert_eq!(&buffer[..2], &[0x80, 0x01]);
    assert_eq!(binary_put_uvarint(&mut buffer, u64::MAX), 10);
    assert_eq!(&buffer[..10], &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);

    for value in [0u64, 1, 127, 128, 300, 1 << 32, u64::MAX] {
        let n = binary_put_uvarint(&mut buffer, value);
        assert_eq!(binary_uvarint(&buffer[..n]), (value, n as i64), "{value} survives a round trip");
    }
}

#[test]
fn only_a_type_with_an_algorithm_hashes() {
    assert!(new_checksum_from_data(CHECKSUM_NONE, b"hello").is_none());
    assert!(new_checksum_from_data(CHECKSUM_INVALID, b"hello").is_none());
    assert!(new_checksum_from_data(CHECKSUM_MULTIPART, b"hello").is_none(), "a flag without an algorithm is not a checksum");

    let hashed = new_checksum_from_data(CHECKSUM_CRC32, b"123456789").expect("CRC32 has a hasher");
    assert_eq!(hashed.raw, DIGEST);
    assert_eq!(hashed.encoded, "y/Q5Jg==");
    assert_eq!(hashed.want_parts, 0);
    assert_eq!(hashed.type_, CHECKSUM_CRC32);

    assert_eq!(new_checksum_from_data(CHECKSUM_CRC32_C, b"123456789").expect("CRC32C").encoded, "4waSgw==");
    assert_eq!(new_checksum_from_data(CHECKSUM_CRC64_NVME, b"123456789").expect("CRC64").encoded, "rosUhgp5mIg=");
    assert_eq!(new_checksum_from_data(CHECKSUM_SHA1, b"hello").expect("SHA1").encoded, "qvTGHdzF6KLavt4PO0gs2a6pQ00=");
    assert_eq!(new_checksum_from_data(CHECKSUM_SHA256, b"hello").expect("SHA256").encoded, "LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQ=");

    let flagged = new_checksum_from_data(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_TRAILING, b"123456789").expect("the flags do not change the algorithm");
    assert_eq!(flagged.raw, DIGEST, "the digest is of the content only");
    assert!(flagged.type_.trailing());
}

#[test]
fn a_stored_checksum_is_read_back_as_a_header_map() {
    let bytes = stored(CHECKSUM_CRC32, &DIGEST, &[]);
    let (map, is_multipart) = read_check_sums(&bytes, 0);
    let map = map.expect("one checksum was stored");
    assert_eq!(map.get("CRC32").expect("the algorithm entry"), "y/Q5Jg==");
    assert_eq!(map.get(xhttp::AMZ_CHECKSUM_TYPE).expect("the object type entry"), xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
    assert!(!is_multipart);

    let two = [bytes.as_slice(), stored(CHECKSUM_SHA256, &[7u8; 32], &[]).as_slice()].concat();
    let (map, _) = read_check_sums(&two, 0);
    let map = map.expect("two checksums were stored");
    assert_eq!(map.len(), 3, "CRC32, SHA256 and one object type");
    assert_eq!(map.get("SHA256").expect("the second digest"), "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=");
}

#[test]
fn reading_a_part_of_a_non_multipart_checksum_yields_nothing() {
    let bytes = stored(CHECKSUM_CRC32, &DIGEST, &[]);
    assert_eq!(read_check_sums(&bytes, 2), (None, false), "the checksum belongs to part 1, so part 2 has none");
}

#[test]
fn a_multipart_checksum_reports_its_part_count_in_the_value() {
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART, &DIGEST, &[0x03]);
    let (map, is_multipart) = read_check_sums(&bytes, 0);
    let map = map.expect("the checksum was read");
    assert!(is_multipart);
    assert_eq!(map.get("CRC32").expect("the value"), "y/Q5Jg==-3", "the count is part of a composite value");
    assert_eq!(map.get(xhttp::AMZ_CHECKSUM_TYPE).expect("the object type"), xhttp::AMZ_CHECKSUM_TYPE_COMPOSITE);

    let (map, _) = read_check_sums(&bytes, 1);
    assert_eq!(map, None, "a part of a checksum that does not carry the parts is not known");
}

#[test]
fn a_full_object_multipart_checksum_keeps_its_plain_value() {
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_FULL_OBJECT, &DIGEST, &[0x03]);
    let (map, is_multipart) = read_check_sums(&bytes, 0);
    let map = map.expect("the checksum was read");
    assert!(is_multipart);
    assert_eq!(map.get("CRC32").expect("the value"), "y/Q5Jg==", "a full object checksum is not counted");
    assert_eq!(map.get(xhttp::AMZ_CHECKSUM_TYPE).expect("the object type"), xhttp::AMZ_CHECKSUM_TYPE_FULL_OBJECT);
}

#[test]
fn a_multipart_checksum_that_carries_the_parts_returns_the_requested_one() {
    let parts = [1u8, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x03]);
    let bytes = [bytes.as_slice(), &parts].concat();

    let (map, _) = read_check_sums(&bytes, 2);
    assert_eq!(map.expect("part 2 has a checksum").get("CRC32").expect("the part entry"), "AgICAg==");
    let (map, _) = read_check_sums(&bytes, 0);
    assert_eq!(map.expect("the whole checksum was read").get("CRC32").expect("the value"), "y/Q5Jg==-3");
    let (map, _) = read_check_sums(&bytes, 9);
    assert_eq!(map, None, "a part past the end has no checksum, and no other entry is kept");
}

#[test]
fn a_corrupt_stored_stream_stops_the_reader() {
    let no_digest = stored(CHECKSUM_CRC32, &[], &[]);
    assert_eq!(read_check_sums(&no_digest, 0), (None, false), "the digest is missing");

    let no_algorithm = stored(CHECKSUM_MULTIPART, &[], &[0x00]);
    assert_eq!(read_check_sums(&no_algorithm, 0), (None, false), "a type without an algorithm has no digest length");

    let overflow = stored(CHECKSUM_CRC32, &DIGEST, &[0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01]);
    let (map, _) = read_check_sums(&overflow, 0);
    assert_eq!(map.expect("the checksum before the corrupt bytes is kept").get("CRC32").expect("the digest"), "y/Q5Jg==", "an overflowing type uvarint ends the read after what was already parsed");

    let huge_count = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0xff, 0xff, 0xff, 0xff, 0x0f]);
    assert_eq!(read_check_sums(&huge_count, 0), (None, true), "a part count that cannot fit the input is corrupt, but the stream was multipart");

    assert_eq!(read_check_sums(&[], 0), (None, false), "nothing was stored");
}

#[test]
fn every_part_digest_of_a_stored_checksum_is_read() {
    let parts = [1u8, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x03]);
    let bytes = [bytes.as_slice(), &parts].concat();
    let read = read_part_check_sums(&bytes);
    assert_eq!(read.len(), 3);
    for (index, part) in read.iter().enumerate() {
        assert_eq!(part.as_ref().expect("a part entry").get("CRC32").expect("the part digest"), ["AQEBAQ==", "AgICAg==", "AwMDAw=="][index]);
    }

    assert_eq!(read_part_check_sums(&[]), Vec::new(), "nothing was stored");
    let plain = stored(CHECKSUM_CRC32, &DIGEST, &[]);
    assert_eq!(read_part_check_sums(&plain), Vec::new(), "no part count follows a plain checksum");
    let counted = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART, &DIGEST, &[0x03]);
    assert_eq!(read_part_check_sums(&counted), Vec::new(), "the count is known but the digests were never stored");
}

#[test]
fn a_stored_part_count_never_allocates_more_than_the_input_can_hold() {
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0xff, 0xff, 0xff, 0xff, 0x0f]);
    let bytes = [bytes.as_slice(), &[5u8, 5, 5, 5, 6, 6, 6, 6]].concat();
    let read = read_part_check_sums(&bytes);
    assert_eq!(read.len(), 2, "only the two digests that are present are read");
    assert_eq!(read[1].as_ref().expect("the second part").get("CRC32").expect("the digest"), "BgYGBg==");

    let first = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x01]);
    let first = [first.as_slice(), &[1u8, 1, 1, 1]].concat();
    let second = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x03]);
    let second = [second.as_slice(), &[2u8, 2, 2, 2]].concat();
    let read = read_part_check_sums(&[first.as_slice(), &second].concat());
    assert_eq!(read.len(), 1, "the entries of the first record are reused, and the second stops at its one digest");
    assert_eq!(read[0].as_ref().expect("the part that was read last").get("CRC32").expect("the digest"), "AgICAg==");
}

#[test]
fn a_part_record_that_is_cut_short_stops_the_reader() {
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x01]);
    assert_eq!(read_part_check_sums(&bytes), Vec::new(), "the digest of the part is missing");

    let truncated = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &[1, 2], &[]);
    assert_eq!(read_part_check_sums(&truncated), Vec::new(), "two bytes are not a CRC32 digest");

    let no_count = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x80]);
    assert_eq!(read_part_check_sums(&no_count), Vec::new(), "the part count never ends");

    let no_algorithm = stored(CHECKSUM_MULTIPART, &DIGEST, &[0x01]);
    assert_eq!(read_part_check_sums(&no_algorithm), Vec::new(), "a type without an algorithm has no digest length");
}

#[test]
fn a_multipart_tail_whose_part_count_overflows_a_uvarint_is_corrupt() {
    let corrupt_count = [0x80u8, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
    let bytes = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART, &DIGEST, &corrupt_count);
    assert_eq!(read_check_sums(&bytes, 0), (None, true), "the part count does not fit a uvarint, so the checksum is dropped while the stream stays multipart");
}

#[test]
fn a_later_record_grows_the_part_list_the_first_record_started() {
    let first = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x01]);
    let first = [first.as_slice(), &[1u8, 1, 1, 1]].concat();
    let second = stored(CHECKSUM_CRC32 | CHECKSUM_MULTIPART | CHECKSUM_INCLUDES_MULTIPART, &DIGEST, &[0x03]);
    let second = [second.as_slice(), &[2u8, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4]].concat();
    let read = read_part_check_sums(&[first.as_slice(), &second].concat());
    assert_eq!(read.len(), 3, "the second record promises three parts, so two more entries are made room for");
    let got: Vec<String> = read.iter().map(|entry| entry.as_ref().expect("a part entry").get("CRC32").expect("the part digest").clone()).collect();
    assert_eq!(got, ["AgICAg==", "AwMDAw==", "BAQEBA=="], "the entry the first record filled is overwritten by the part stored at the same index");
}

#[test]
fn a_stream_that_never_ends_its_algorithm_uvarint_holds_no_record() {
    assert_eq!(read_part_check_sums(&[0x80]), Vec::new(), "the algorithm uvarint runs out of bytes");
    let overflowing = [0x80u8; 11];
    assert_eq!(read_part_check_sums(&overflowing), Vec::new(), "an algorithm number that cannot fit a uvarint ends the read");
}