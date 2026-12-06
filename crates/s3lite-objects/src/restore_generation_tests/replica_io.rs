use super::object_upload::hello_body;
use super::*;
use crate::internal::crypto::{self, Type as _};
use crate::internal::hash;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use s3lite_ports::ports::object::ObjectRef;
use s3lite_service_core::cmd::{hmac_sha256, metadata_encrypter};
use s3lite_time::Timestamp;
use s3lite_types::reloc::readers::new_put_obj_reader;
use std::io::Cursor;
use tokio::io::AsyncReadExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_encrypted_stream_stores_an_encrypted_checksum_of_the_plaintext() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let object = ObjectRef::new("reports", "report.csv");
    let bytes = b"quantity,price\n3,28\n";
    let ctx = Ctx::background();
    let kind = hash::CHECKSUM_CRC32_C;
    let raw = Arc::new(
        hash::new_reader(
            &ctx,
            Box::new(hash::PlainReader(Box::new(Cursor::new(bytes)))),
            hash::Options {
                size: -1,
                actual_size: -1,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    raw.add_server_side_checksum_hasher(kind);

    let customer_key = [5; 32];
    let object_key = crypto::generate_key(&customer_key, None);
    let sealed = object_key.seal(
        &customer_key,
        crypto::generate_iv(None),
        &crypto::SSEC.string(),
        crypto::ObjectPath {
            bucket: object.bucket,
            object: object.object,
        },
    );
    let ciphertext: sio::DareReader<_> = sio::encrypt_reader(
        hash::ArcReaderIo(raw.clone()),
        sio::Config {
            key: object_key.0.to_vec(),
            min_version: sio::VERSION20,
            ..Default::default()
        },
    )
    .unwrap();
    let encrypted = Arc::new(
        hash::new_reader(
            &ctx,
            Box::new(hash::PlainReader(Box::new(ciphertext))),
            hash::Options {
                size: -1,
                actual_size: -1,
                ..Default::default()
            },
        )
        .unwrap(),
    );
    let mut body = new_put_obj_reader(raw);
    body.with_encryption(encrypted, &object_key).unwrap();
    let options = ObjectOptions {
        versioned: true,
        user_defined: crypto::SSEC.create_metadata(None, &sealed),
        want_server_side_checksum_type: kind,
        encrypt_fn: Some(metadata_encrypter(object_key.clone())),
        ..Default::default()
    };

    let stored = set
        .put_object(object.bucket, object.object, &mut body, options)
        .await
        .unwrap();
    assert_eq!(stored.size, sio::encrypted_size(bytes.len() as u64).unwrap() as i64);
    assert_eq!(stored.parts[0].actual_size, bytes.len() as i64);
    let mut expected = hash::new_checksum_from_data(kind, bytes).unwrap();
    let expected = expected.append_to(Vec::new(), None);
    assert_ne!(stored.checksum, expected);
    let mut opened = Vec::new();
    let key = hmac_sha256(&object_key.0, b"object-checksum");
    sio::decrypt(
        &mut opened,
        &mut Cursor::new(stored.checksum),
        sio::Config {
            key,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(opened, expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_customer_encrypted_replica_preserves_its_ciphertext_and_plaintext_checksum() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let object = ObjectRef::new("reports", "report.csv");
    let plaintext = b"quantity,price\n3,28\n";
    let customer_key = [5u8; 32];
    let object_key = crypto::generate_key(&customer_key, None);
    let sealed = object_key.seal(
        &customer_key,
        crypto::generate_iv(None),
        &crypto::SSEC.string(),
        crypto::ObjectPath {
            bucket: object.bucket,
            object: object.object,
        },
    );
    let mut ciphertext = Vec::new();
    sio::encrypt(
        &mut ciphertext,
        &mut Cursor::new(plaintext),
        sio::Config {
            key: object_key.0.to_vec(),
            min_version: sio::VERSION20,
            ..Default::default()
        },
    )
    .unwrap();
    let mut checksum = hash::new_checksum_from_data(hash::CHECKSUM_CRC32_C, plaintext).unwrap();
    let checksum = checksum.append_to(Vec::new(), None);
    let mut metadata = crypto::SSEC.create_metadata(None, &sealed);
    metadata.insert(REPLICATION_SSEC_CHECKSUM_HEADER.get().into(), STANDARD.encode(&checksum));
    let version_id = object_info().version_id;
    let options = ObjectOptions {
        versioned: true,
        version_id: version_id.clone(),
        replication_request: true,
        user_defined: metadata,
        ..Default::default()
    };
    let reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(ciphertext.clone())))),
        hash::Options {
            size: ciphertext.len() as i64,
            actual_size: plaintext.len() as i64,
            ..Default::default()
        },
    )
    .unwrap();
    let stored = set
        .put_object(
            object.bucket,
            object.object,
            &mut new_put_obj_reader(Arc::new(reader)),
            options.clone(),
        )
        .await
        .unwrap();
    assert_eq!(stored.version_id, version_id);
    let generation = set
        .read_restore_generation(
            &Ctx::background(),
            VersionRef {
                bucket: object.bucket,
                object: object.object,
                version_id: &version_id,
            },
        )
        .await
        .unwrap();
    assert_eq!(generation.fi.checksum, Some(checksum));
    assert!(!generation.fi.metadata.contains_key(REPLICATION_SSEC_CHECKSUM_HEADER.get()));

    let mut next_replica = set
        .get_object_n_info(object, None, &::http::HeaderMap::new(), options)
        .await
        .unwrap();
    let mut replicated = Vec::new();
    next_replica.reader.read_to_end(&mut replicated).await.unwrap();
    assert_eq!(replicated, ciphertext);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replicated_version_under_legal_hold_accepts_metadata_and_rejects_different_content() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let version_id = object_info().version_id;
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let upload = ObjectOptions {
        versioned: true,
        version_id: version_id.clone(),
        m_time: at,
        user_defined: HashMap::from([(legal_hold_key(), "ON".into())]),
        ..Default::default()
    };
    let stored = set
        .put_object("reports", "report.csv", &mut hello_body(), upload.clone())
        .await
        .unwrap();
    assert_eq!(stored.user_defined[&legal_hold_key()], "ON");

    let replicated = ObjectOptions {
        replica_lock_reconcile: true,
        replication_request: true,
        m_time: Timestamp::from_secs_nanos(1_700_000_001, 0),
        user_defined: HashMap::from([("content-type".into(), "text/csv".into())]),
        ..upload
    };
    let retried = set
        .put_object("reports", "report.csv", &mut hello_body(), replicated.clone())
        .await
        .unwrap();
    assert_eq!(retried.version_id, version_id);
    assert_eq!(retried.content_type, "text/csv");
    assert_eq!(retried.user_defined[&legal_hold_key()], "ON");

    let different = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(Cursor::new(b"world")))),
        hash::Options {
            size: 5,
            actual_size: 5,
            ..Default::default()
        },
    )
    .unwrap();
    let refused = set
        .put_object(
            "reports",
            "report.csv",
            &mut new_put_obj_reader(Arc::new(different)),
            replicated,
        )
        .await
        .unwrap_err();
    let locked = refused.downcast_ref::<ObjectLocked>().expect("protected replica");
    assert_eq!(locked.version_id, version_id);

    let mut opened = set
        .get_object_n_info(
            ObjectRef::new("reports", "report.csv"),
            None,
            &::http::HeaderMap::new(),
            ObjectOptions {
                version_id,
                versioned: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(opened.obj_info.mod_time, retried.mod_time);
    assert_eq!(opened.obj_info.user_defined[&legal_hold_key()], "ON");
    let mut data = Vec::new();
    opened.reader.read_to_end(&mut data).await.unwrap();
    assert_eq!(data, b"hello");
}

#[tokio::test]
async fn a_data_movement_upload_keeps_the_stored_etag_and_modification_time() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let stored_etag = "b1946ac92492d2347c6235b4d2611184-1";
    let id = object_info().version_id;
    let options = ObjectOptions {
        version_id: id.clone(),
        data_movement: true,
        preserve_e_tag: stored_etag.into(),
        m_time: at,
        no_audit_log: true,
        ..Default::default()
    };
    let written = set
        .put_object("reports", "report.csv", &mut hello_body(), options)
        .await
        .unwrap();
    assert_eq!(written.e_tag, stored_etag);
    let snapshot = set
        .read_restore_generation(
            &Ctx::background(),
            VersionRef {
                bucket: "reports",
                object: "report.csv",
                version_id: &id,
            },
        )
        .await
        .unwrap();
    assert_eq!(snapshot.fi.mod_time, at);
    assert_eq!(extract_e_tag(&snapshot.fi.metadata), stored_etag);
    assert!(
        !snapshot
            .fi
            .metadata
            .contains_key(&*s3lite_types::reloc::erasure::X_SRV_DATA_MOV)
    );
}
