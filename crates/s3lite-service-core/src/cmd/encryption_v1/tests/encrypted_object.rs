use crate::cmd::*;
use crate::internal::http as xhttp;
use s3lite_sio as sio;
use crate::cmd::{BlocksRequest, decrypt_blocks_request_r, decrypt_e_tag, decrypt_e_tags, get_decrypted_e_tag, hmac_sha256, try_decrypt_e_tag};
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, ObjectPartInfo};
use std::collections::HashMap;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_crypto::internal::crypto;
use std::io::{Cursor, Read};
use crate::cmd::encryption_v1::tests::constants::{BUCKET, OBJECT};
use crate::cmd::encryption_v1::tests::headers_key::{config, config_without_kms, copy_source_headers, customer_headers, headers_of, info_of, no_headers, read_all, sealing_key, stored};

#[test]
fn an_encrypted_part_without_a_content_md5_keeps_its_empty_etag() {
    let object_key = crypto::ObjectKey([7; 32]);
    let stored_tag = hex::encode(object_key.seal_e_tag(&[]));
    assert_eq!(try_decrypt_e_tag(&object_key.0, &stored_tag, false), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etag_of_an_encrypted_object_is_unsealed_when_the_key_is_known_and_kept_otherwise() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let md5 = [0xabu8; 16];
    let sealed = hex::encode(key.seal_e_tag(&md5));
    let object = ObjectInfo { e_tag: sealed.clone(), user_defined: metadata.clone(), bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };
    assert_eq!(decrypt_e_tag(&key, &object).unwrap(), hex::encode(md5));
    assert!(decrypt_e_tag(&key, &ObjectInfo { e_tag: "zz".to_string(), ..Default::default() }).is_err(), "not hex");

    // an ETag of a multipart object (32 hex digits, a dash and the number of parts) is not sealed
    let multipart = |e_tag: &str| ObjectInfo { e_tag: e_tag.to_string(), ..Default::default() };
    let plain = "0123456789abcdef0123456789abcdef-3";
    assert_eq!(decrypt_e_tag(&key, &multipart(plain)).unwrap(), plain);
    for broken in ["0123456789abcdef0123456789abcdef-3-4", "0123456789abcdef-3", "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz-3", "0123456789abcdef0123456789abcdef-x"] {
        assert!(s3lite_errkit::has(&decrypt_e_tag(&key, &multipart(broken)).unwrap_err(), &TamperError::ObjectTampered), "{broken}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etag_of_an_encrypted_object_is_read_back_by_the_headers_of_the_request_and_the_key_it_is_sealed_with() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let md5 = [0xabu8; 16];
    let sealed = hex::encode(key.seal_e_tag(&md5));
    let object = ObjectInfo { e_tag: sealed.clone(), user_defined: metadata.clone(), bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };

    let headers = no_headers();
    assert_eq!(get_decrypted_e_tag(config, &headers, &object, false).await, hex::encode(md5), "an SSE-S3 object");
    let md5_of_content = ObjectInfo { e_tag: "0123456789abcdef0123456789abcdef".to_string(), ..object.clone() };
    assert_eq!(get_decrypted_e_tag(config, &headers, &md5_of_content, false).await, md5_of_content.e_tag, "an ETag that is the MD5 of the content is returned");
    let mut multi = object.clone();
    multi.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
    assert_eq!(get_decrypted_e_tag(config, &headers, &multi, false).await, sealed);
    assert_eq!(get_decrypted_e_tag(config_without_kms(), &headers, &object, false).await, sealed, "without the KMS the key is out of reach");
    let bad_copy_key = headers_of(&[(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_COPY_CUSTOMER_ALGORITHM, "AES256")]);
    assert_eq!(get_decrypted_e_tag(config, &bad_copy_key, &object, true).await, sealed, "a copy source key that cannot be parsed");
    let (ssec_metadata, _) = stored(config, customer_headers(&[1u8; 32]), b"x").await;
    let ssec = ObjectInfo { e_tag: format!("{}{}", "ab".repeat(8), "cd".repeat(16)), user_defined: ssec_metadata, ..Default::default() };
    assert_eq!(get_decrypted_e_tag(config, &headers, &ssec, false).await, "cd".repeat(16), "the last 32 characters of the sealed ETag of an SSE-C object");

    assert_eq!(try_decrypt_e_tag(&key.0, &sealed, true), hex::encode(md5));
    assert_eq!(try_decrypt_e_tag(&key.0[..16], &sealed, true), sealed, "a short key opens nothing");
    assert_eq!(try_decrypt_e_tag(&key.0, "not hex", true), "not hex");
    assert_eq!(try_decrypt_e_tag(&key.0, &"ab".repeat(40), true), "ab".repeat(40), "bytes that are no sealed ETag");
    assert_eq!(try_decrypt_e_tag(&key.0, &format!("{}{}", "11".repeat(4), "cd".repeat(16)), false), "cd".repeat(16));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_etags_and_sizes_of_a_listing_of_encrypted_objects_are_made_readable() {
    let config = config();
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let md5 = [0x5au8; 16];
    let e_tag = hex::encode(key.seal_e_tag(&md5));
    let sealed = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), e_tag: e_tag.clone(), user_defined: metadata, size: 132, actual_size: Some(100), ..Default::default() };
    let plain = ObjectInfo { name: "plain".to_string(), e_tag: "0123456789abcdef0123456789abcdef".to_string(), size: 7, ..Default::default() };
    let (customer_metadata, _) = stored(config, customer_headers(&[1u8; 32]), b"x").await;
    let by_customer = ObjectInfo { name: "customer".to_string(), e_tag: e_tag.clone(), user_defined: customer_metadata, size: 50, actual_size: Some(10), ..Default::default() };

    let mut objects = vec![sealed.clone(), plain.clone(), by_customer];
    let cancel = tokio_util::sync::CancellationToken::new();
    decrypt_e_tags(&cancel, config.kms.kms().as_deref(), &mut objects).await.expect("decrypt the ETags");
    assert_eq!(objects[0].e_tag, hex::encode(md5));
    assert_eq!(objects[0].size, 100);
    assert_eq!((objects[1].e_tag.as_str(), objects[1].size), (plain.e_tag.as_str(), 7), "a plain object is left as it is");
    assert_eq!(objects[2].size, 10);

    let mut none: Vec<ObjectInfo> = Vec::new();
    decrypt_e_tags(&cancel, None, &mut none).await.unwrap();
    let mut without_key = vec![sealed.clone()];
    assert!(decrypt_e_tags(&cancel, None, &mut without_key).await.is_err(), "the KMS is needed for the object keys");
    let mut unreadable = vec![ObjectInfo { e_tag: "not-an-etag".to_string(), user_defined: objects[2].user_defined.clone(), size: 5, actual_size: Some(5), ..Default::default() }];
    assert!(decrypt_e_tags(&cancel, None, &mut unreadable).await.is_err());

    let mut damaged_tag = hex::decode(&sealed.e_tag).unwrap();
    *damaged_tag.last_mut().unwrap() ^= 1;
    let mut damaged = [ObjectInfo { e_tag: hex::encode(&damaged_tag), ..sealed }];
    let error = decrypt_e_tags(&cancel, config.kms.kms().as_deref(), &mut damaged).await.unwrap_err();
    assert_eq!(error.to_string(), "sio: data is not authentic");
    assert_eq!(damaged[0].e_tag, hex::encode(damaged_tag));
}

/// A multipart object sealed by the KMS: its info, the encrypted stream of all parts and the plain content.
async fn sealed_object(config: HostPorts<'static>, plain_sizes: &[usize]) -> (ObjectInfo, Vec<u8>, Vec<u8>) {
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3, &mut metadata).await;
    let (mut parts, mut stream, mut plain) = (Vec::new(), Vec::new(), Vec::new());
    for (index, size) in plain_sizes.iter().enumerate() {
        let content: Vec<u8> = (0..*size).map(|offset| (offset + index) as u8).collect();
        let number = index + 1;
        let part_key = hmac_sha256(&key.0, &(number as u32).to_le_bytes());
        let reader: Box<dyn Read + Send> = sio::encrypt_reader(Cursor::new(content.clone()), sio::Config { key: part_key, min_version: sio::VERSION20, ..Default::default() }).unwrap();
        let encrypted = read_all(reader).unwrap();
        parts.push(ObjectPartInfo { number, size: encrypted.len() as i64, actual_size: *size as i64, ..Default::default() });
        stream.extend_from_slice(&encrypted);
        plain.extend_from_slice(&content);
    }
    metadata.insert(crypto::META_MULTIPART.to_string(), String::new());
    let info = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: stream.len() as i64, e_tag: "0123456789abcdef0123456789abcdef-2".to_string(), user_defined: metadata, parts, ..Default::default() };
    (info, stream, plain)
}

/// Reads with a buffer of `chunk` bytes until the end; a byte at a time stops after the first thousand bytes.
fn read_in_chunks(mut reader: impl Read, chunk: usize) -> Vec<u8> {
    let (mut read, mut buffer) = (Vec::new(), vec![0u8; chunk]);
    loop {
        let count = reader.read(&mut buffer).unwrap();
        if count == 0 || (chunk == 1 && read.len() > 1000) {
            break; // a byte at a time: the first thousand bytes are enough
        }
        read.extend_from_slice(&buffer[..count]);
    }
    read
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multipart_object_is_decrypted_part_by_part_whatever_the_size_of_the_reads() {
    fn blocks(info: &ObjectInfo) -> BlocksRequest<'_> {
        BlocksRequest { seq_number: 0, part_start: 0, object_info: info, copy_source: false }
    }
    let config = config();
    let (info, stream, plain) = sealed_object(config, &[70_000, 10, 130_000]).await;

    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &no_headers(), blocks(&info)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), plain);

    for chunk in [1usize, 777, 65_536, 100_000] {
        let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &no_headers(), blocks(&info)).await.unwrap();
        let read = read_in_chunks(reader, chunk);
        assert_eq!(read, plain[..read.len()], "reads of {chunk} bytes");
        if chunk != 1 {
            assert_eq!(read.len(), plain.len());
        }
    }

    // a range that starts in the second part
    let (offset, length, skip, sequence, part_start, error) = info.get_decrypted_range(Some(&HTTPRangeSpec { is_suffix_length: false, start: 70_005, end: 70_008 }));
    assert!(error.is_none());
    assert_eq!((part_start, sequence, skip), (1, 0, 5));
    let tail = stream[offset as usize..(offset + length) as usize].to_vec();
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(tail)), &no_headers(), BlocksRequest { seq_number: sequence, part_start, object_info: &info, copy_source: false }).await.unwrap();
    let read = read_all(reader).unwrap();
    assert_eq!(read[skip as usize..skip as usize + 4], plain[70_005..70_009]);

    // a truncated stream is an error, and after the last part the reader keeps returning the end of the data
    let cut = stream[..stream.len() - 5].to_vec();
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(cut)), &no_headers(), blocks(&info)).await.unwrap();
    assert!(read_all(reader).is_err());
    let mut reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream)), &no_headers(), blocks(&info)).await.unwrap();
    let mut sink = Vec::new();
    reader.read_to_end(&mut sink).unwrap();
    assert_eq!(reader.read(&mut [0u8; 8]).unwrap(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_multipart_object_of_the_client_key_and_a_single_part_copy_source_are_decrypted_with_the_right_keys() {
    let (config, key) = (config(), [4u8; 32]);
    let mut metadata = HashMap::new();
    let object_key = sealing_key(config, &crypto::SSEC, &mut metadata).await;
    metadata.insert(crypto::META_MULTIPART.to_string(), String::new());
    let content = vec![9u8; 1000];
    let part_key = hmac_sha256(&object_key.0, &1u32.to_le_bytes());
    let reader: Box<dyn Read + Send> = sio::encrypt_reader(Cursor::new(content.clone()), sio::Config { key: part_key, min_version: sio::VERSION20, ..Default::default() }).unwrap();
    let stream = read_all(reader).unwrap();
    let parts = vec![ObjectPartInfo { number: 1, size: stream.len() as i64, actual_size: 1000, ..Default::default() }];
    let info = ObjectInfo { bucket: BUCKET.to_string(), name: OBJECT.to_string(), size: stream.len() as i64, e_tag: "0123456789abcdef0123456789abcdef-1".to_string(), user_defined: metadata, parts, ..Default::default() };
    let request = |copy_source| BlocksRequest { seq_number: 0, part_start: 0, object_info: &info, copy_source };

    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &customer_headers(&key), request(false)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), content);
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &copy_source_headers(&key), request(true)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), content, "the source of a copy has its own key headers");
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(stream.clone())), &customer_headers(&key), request(true)).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), content, "a copy without source key headers falls back to the key of the request");
    assert!(decrypt_blocks_request_r(config, Box::new(Cursor::new(stream)), &no_headers(), request(false)).await.is_err(), "no key");

    // a single part object read as the source of a copy
    let (single_metadata, single) = stored(config, customer_headers(&key), b"single part").await;
    let single_info = info_of(single_metadata, &single);
    let copy = BlocksRequest { seq_number: 0, part_start: 0, object_info: &single_info, copy_source: true };
    let reader = decrypt_blocks_request_r(config, Box::new(Cursor::new(single)), &copy_source_headers(&key), copy).await.unwrap();
    assert_eq!(read_all(reader).unwrap(), b"single part");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_range_of_the_encrypted_stream_that_holds_a_range_of_the_object_is_computed_per_part() {
    let config = config();
    let (info, _, _) = sealed_object(config, &[200_000, 100_000]).await;
    let (offset, length, skip, sequence, part_start, error) = info.get_decrypted_range(None);
    assert!(error.is_none());
    assert_eq!((offset, length, skip, sequence, part_start), (0, info.size, 0, 0, 0));

    // inside the first part, from the third package of 64 KiB on
    let range = HTTPRangeSpec { is_suffix_length: false, start: 140_000, end: 150_000 };
    let (offset, length, skip, sequence, part_start, error) = info.get_decrypted_range(Some(&range));
    assert!(error.is_none());
    assert_eq!((part_start, sequence, skip), (0, 2, 140_000 - 2 * 65_536));
    assert_eq!(offset, 2 * (65_536 + 32));
    assert_eq!(length, 65_536 + 32);

    // from the first part into the second, and the last bytes of the object
    let across = HTTPRangeSpec { is_suffix_length: false, start: 199_990, end: 200_010 };
    let (_, _, _, _, part_start, error) = info.get_decrypted_range(Some(&across));
    assert!(error.is_none());
    assert_eq!(part_start, 0);
    let last = HTTPRangeSpec { is_suffix_length: true, start: -10, end: -1 };
    let (_, length, _, _, part_start, error) = info.get_decrypted_range(Some(&last));
    assert!(error.is_none());
    assert_eq!(part_start, 1);
    assert!(length > 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_object_that_no_encryption_could_have_produced_has_no_encrypted_range() {
    let config = config();
    let (info, _, _) = sealed_object(config, &[200_000, 100_000]).await;
    let range = HTTPRangeSpec { is_suffix_length: false, start: 140_000, end: 150_000 };

    let (_, _, _, _, _, error) = ObjectInfo { size: 100, ..Default::default() }.get_decrypted_range(None);
    assert!(error.is_some(), "an object that is not encrypted has no encrypted range");
    let mut broken = info.clone();
    broken.parts[0].size = 10;
    let (_, _, _, _, part_start, error) = broken.get_decrypted_range(Some(&range));
    assert!(error.is_none() && part_start == 0, "parts that no encryption could produce are not parts: the stream is read as a whole");
    let mut single = info_of(info.user_defined.clone(), &[0u8; 100]);
    single.user_defined.remove(crypto::META_MULTIPART);
    single.size = 3;
    let (_, _, _, _, _, error) = single.get_decrypted_range(Some(&range));
    assert!(error.is_some(), "a size no encryption could produce");

    assert_eq!(ObjectInfo { size: 100, ..Default::default() }.encrypted_size(), 132);
    assert_eq!(ObjectInfo { size: 0, ..Default::default() }.encrypted_size(), 0);
}

#[tokio::test]
async fn a_buffer_of_the_size_of_a_part_ends_the_part_and_a_stream_that_is_cut_inside_a_part_is_an_error() {
    let config = config();
    let (info, stream, plain) = sealed_object(config, &[70_000, 130_000]).await;
    let first_part = info.parts[0].size as usize;
    let open = |bytes: Vec<u8>| {
        let info = info.clone();
        async move { decrypt_blocks_request_r(config, Box::new(Cursor::new(bytes)), &no_headers(), BlocksRequest { seq_number: 0, part_start: 0, object_info: &info, copy_source: false }).await.unwrap() }
    };

    // the buffer holds exactly what the first part has: nothing is left to read into from the second one
    let mut reader = open(stream.clone()).await;
    let mut buffer = vec![0u8; 70_000];
    assert_eq!(reader.read(&mut buffer).unwrap(), 70_000);
    assert_eq!(buffer[..], plain[..70_000]);
    assert_eq!(reader.read(&mut []).unwrap(), 0, "an empty buffer reads nothing");

    // the stream ends inside the first part, inside the second one, and where the first one ends
    assert!(open(stream[..first_part - 5].to_vec()).await.read(&mut vec![0u8; 100_000]).is_err());
    assert!(open(stream[..first_part + 20].to_vec()).await.read(&mut vec![0u8; 100_000]).is_err());
    assert_eq!(open(stream[..first_part].to_vec()).await.read(&mut vec![0u8; 100_000]).unwrap(), 70_000);
}

#[tokio::test]
async fn the_etag_of_an_object_sealed_by_a_key_of_the_kms_or_read_with_a_copy_key_and_the_ranges_that_do_not_fit_the_object() {
    use crate::cmd::ObjectInfoEncRange;
    let config = config();
    // the ETag of an SSE-KMS object is the last 32 characters of the stored one, unless the object is the source of a copy
    let mut metadata = HashMap::new();
    let key = sealing_key(config, &crypto::S3KMS, &mut metadata).await;
    let md5 = [0x11u8; 16];
    let sealed = hex::encode(key.seal_e_tag(&md5));
    let object = ObjectInfo { e_tag: format!("{}{}", "ab".repeat(8), "cd".repeat(16)), user_defined: metadata.clone(), bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };
    assert_eq!(get_decrypted_e_tag(config, &no_headers(), &object, false).await, "cd".repeat(16));
    let copied = ObjectInfo { e_tag: sealed, ..object.clone() };
    assert_eq!(get_decrypted_e_tag(config, &no_headers(), &copied, true).await, hex::encode(md5), "the source of a copy of an SSE-KMS object");
    // the key of the copy source of an object that the client sealed
    let client_key = [6u8; 32];
    let (ssec_metadata, _) = stored(config, customer_headers(&client_key), b"x").await;
    let ssec = ObjectInfo { e_tag: "ab".repeat(32), user_defined: ssec_metadata, bucket: BUCKET.to_string(), name: OBJECT.to_string(), ..Default::default() };
    assert_eq!(get_decrypted_e_tag(config, &copy_source_headers(&client_key), &ssec, true).await.len(), 64);

    // a range that starts behind the end of the object has no part to start in
    let mut metadata = HashMap::new();
    sealing_key(config, &crypto::S3, &mut metadata).await;
    let single = ObjectInfo { size: sio::encrypted_size(100).unwrap() as i64, user_defined: metadata, ..Default::default() };
    let (.., error) = single.get_decrypted_range(Some(&HTTPRangeSpec { is_suffix_length: false, start: 5000, end: 6000 }));
    assert!(error.is_some());

    assert_eq!(single.encrypted_size(), sio::encrypted_size(single.size as u64).unwrap() as i64);
}
