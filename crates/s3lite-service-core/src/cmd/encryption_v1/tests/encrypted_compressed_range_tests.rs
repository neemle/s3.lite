use super::headers_key::{config, config_without_kms, info_of, no_headers, s3_headers, stored};
use crate::cmd::{CompressedStart, EncryptionError, decrypt_object_meta_with, metadata_encrypter, new_get_object_reader};
use s3lite_crypto::internal::crypto::ObjectKey;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectPartInfo};
use s3lite_types::reloc::{misc::COMPRESSION_ALGORITHM_V2, reserved::RESERVED_METADATA_PREFIX};
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_range_of_an_encrypted_compressed_object_uses_the_sealed_index() {
    let block = 1 << 20;
    let mut plain = vec![b'w'; block];
    plain.extend(vec![b'e'; block]);
    let (sink, mut source) = tokio::io::duplex(64 << 10);
    let (index, compressed) = tokio::join!(
        async {
            let mut writer = s3lite_s2::new_writer(sink, vec![s3lite_s2::writer_block_size(block)]);
            assert_eq!(writer.write_from(&plain[..]).await.unwrap(), plain.len());
            let (index, closed) = writer.close_index().await;
            closed.unwrap();
            s3lite_s2::remove_index_headers(&index)
        },
        async {
            let mut compressed = Vec::new();
            source.read_to_end(&mut compressed).await.unwrap();
            compressed
        },
    );
    let host = config();
    let (mut metadata, body) = stored(host, s3_headers(), &compressed).await;
    metadata.insert(
        format!("{RESERVED_METADATA_PREFIX}compression"),
        COMPRESSION_ALGORITHM_V2.into(),
    );
    let mut object = info_of(metadata, &body);
    let key = decrypt_object_meta_with(host, &[], &object.bucket, &object.name, &object.user_defined)
        .await
        .unwrap();
    let encrypt = metadata_encrypter(ObjectKey(key.try_into().unwrap()));
    object.actual_size = Some(plain.len() as i64);
    object.parts = vec![ObjectPartInfo {
        number: 1,
        size: body.len() as i64,
        actual_size: plain.len() as i64,
        index: encrypt("compression-index", &index),
        ..Default::default()
    }];

    let start = block + 3;
    let end = start + 6;
    let headers = no_headers();
    let found = CompressedStart::locate(host, &object, start as i64, Some(&headers)).await.unwrap();
    assert_eq!(found.part_skip, 3);
    assert!(found.decrypt_skip > 0);
    let range = HTTPRangeSpec {
        start: start as i64,
        end: end as i64,
        ..Default::default()
    };
    let (mut wrap, offset, length) =
        new_get_object_reader(host, Some(range), object.clone(), &ObjectOptions::default(), &headers)
            .await
            .unwrap();
    assert_eq!(offset + length, body.len() as i64);
    let encrypted = body[offset as usize..].to_vec();
    let mut result = wrap(Box::new(Cursor::new(encrypted)), &headers, Vec::new())
        .await
        .unwrap();
    let mut bytes = Vec::new();
    result.reader.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, &plain[start..=end]);

    let unavailable = config_without_kms();
    let (mut wrap, _, _) = new_get_object_reader(
        unavailable, None, object.clone(), &ObjectOptions::default(), &headers,
    ).await.unwrap();
    let error = wrap(Box::new(Cursor::new(body.clone())), &headers, Vec::new()).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "{error:#}");

    let (mut wrap, offset, length) =
        new_get_object_reader(host, None, object.clone(), &ObjectOptions::default(), &headers)
            .await
            .unwrap();
    assert_eq!((offset, length), (0, body.len() as i64));
    let mut full = wrap(Box::new(Cursor::new(body)), &headers, Vec::new()).await.unwrap();
    bytes.clear();
    full.reader.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(full.obj_info.size, plain.len() as i64);
    assert_eq!(bytes, plain);

    object.parts[0].index.pop();
    let fallback = CompressedStart::locate(host, &object, start as i64, Some(&headers)).await.unwrap();
    assert_eq!((fallback.compressed_offset, fallback.part_skip), (0, start as i64));
}
