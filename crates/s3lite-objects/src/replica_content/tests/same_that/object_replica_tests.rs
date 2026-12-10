use super::*;

#[tokio::test]
async fn data_longer_than_one_read_is_compared_to_its_last_byte() {
    let data: Vec<u8> = (0..(3 * 64 * 1024 + 17)).map(|index| (index % 251) as u8).collect();
    verify(&ObjectInfo::default(), &held(), &data, &data).await.0.unwrap();
    let mut changed = data.clone();
    *changed.last_mut().unwrap() ^= 1;
    let error = verify(&ObjectInfo::default(), &held(), &changed, &data).await.0.unwrap_err();
    assert!(is_locked(&error));
}

#[tokio::test]
async fn a_content_that_cannot_be_opened_or_read_is_an_error_and_not_a_pass() {
    let ctx = Ctx::background();
    let counters = Counters::default();
    let error = verify_locked_replica(&ctx, &ObjectInfo::default(), &held(), counters.failing("incoming is gone"), counters.serving(b"x".to_vec())).await.unwrap_err();
    assert_eq!(error.to_string(), "incoming is gone");
    assert_eq!(counters.opened(), 1, "the stored content is not read after the incoming one failed");
    let counters = Counters::default();
    let error = verify_locked_replica(&ctx, &ObjectInfo::default(), &held(), counters.serving(b"x".to_vec()), counters.failing("stored is gone")).await.unwrap_err();
    assert_eq!(error.to_string(), "stored is gone");
    assert_eq!(counters.closed(), 1, "the reader of the incoming content was closed");
}

#[tokio::test]
async fn a_reader_that_fails_midway_is_an_error_and_is_still_closed() {
    struct Broken;
    impl tokio::io::AsyncRead for Broken {
        fn poll_read(self: std::pin::Pin<&mut Self>, _: &mut std::task::Context<'_>, _: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Err(std::io::Error::other("the drive went away")))
        }
    }
    let closed = Arc::new(AtomicUsize::new(0));
    let flag = closed.clone();
    let open_broken: ReplicaContentOpenFn = Arc::new(move || {
        let reader = counted(Box::new(Broken), flag.clone());
        Box::pin(async move { Ok(reader) })
    });
    let error = verify_locked_replica(&Ctx::background(), &ObjectInfo::default(), &held(), open_broken, Counters::default().serving(Vec::new())).await.unwrap_err();
    assert!(error.to_string().contains("the drive went away"), "{error:?}");
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_replica_that_drops_an_unexpired_compliance_retention_is_refused_before_any_read() {
    let stored = compliant(FAR_FUTURE);
    let weakened = [
        // No retention at all, governance instead of compliance, an earlier date, a date that is not one.
        ObjectInfo::default(),
        ObjectInfo { user_defined: metadata(&[(mode_key(), "GOVERNANCE"), (retain_until_key(), FAR_FUTURE)]), ..Default::default() },
        ObjectInfo { user_defined: metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), "2998-01-01T00:00:00Z")]), ..Default::default() },
        ObjectInfo { user_defined: metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), "not a date")]), ..Default::default() },
    ];
    for incoming in &weakened {
        let (outcome, incoming_reads, stored_reads) = verify(incoming, &stored, b"data", b"data").await;
        assert!(is_locked(&outcome.unwrap_err()));
        assert_eq!((incoming_reads.opened(), stored_reads.opened()), (0, 0), "refused on the metadata alone");
    }
}

#[tokio::test]
async fn a_replica_that_keeps_or_extends_the_compliance_retention_is_compared_by_its_data() {
    let stored = compliant(FAR_FUTURE);
    for until in [FAR_FUTURE, "2999-06-01T00:00:00Z"] {
        let incoming = ObjectInfo { user_defined: metadata(&[(mode_key(), "COMPLIANCE"), (retain_until_key(), until)]), ..Default::default() };
        verify(&incoming, &stored, b"data", b"data").await.0.unwrap();
        let error = verify(&incoming, &stored, b"datb", b"data").await.0.unwrap_err();
        assert!(is_locked(&error), "{until}");
    }
}

#[tokio::test]
async fn a_compliance_retention_that_cannot_be_read_is_never_weakened() {
    // Held, so that the version is protected, with a compliance mode whose date is garbage.
    let stored = with_user_defined(held(), &[(&mode_key(), "COMPLIANCE"), (&retain_until_key(), "garbage")]);
    let (outcome, incoming, stored_reads) = verify(&stored, &stored, b"data", b"data").await;
    assert!(is_locked(&outcome.unwrap_err()));
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
}

#[tokio::test]
async fn a_replica_that_adds_or_removes_customer_key_encryption_is_refused() {
    let (outcome, incoming, stored_reads) = verify(&ssec_object(10), &held(), b"data", b"data").await;
    assert!(is_locked(&outcome.unwrap_err()));
    assert_eq!((incoming.opened(), stored_reads.opened()), (0, 0));
    let (outcome, _, _) = verify(&ObjectInfo::default(), &ssec_object(10), b"data", b"data").await;
    assert!(is_locked(&outcome.unwrap_err()));
}

#[tokio::test]
async fn the_same_ciphertext_under_the_same_seal_is_the_same_object() {
    let (outcome, incoming, stored_reads) = verify(&ssec_object(10), &ssec_object(10), b"ciphertext", b"ciphertext").await;
    outcome.unwrap();
    assert_eq!((incoming.opened(), stored_reads.opened()), (1, 1));
    let error = verify(&ssec_object(10), &ssec_object(10), b"ciphertexT", b"ciphertext").await.0.unwrap_err();
    assert!(is_locked(&error));
}

#[tokio::test]
async fn the_same_ciphertext_with_another_seal_or_size_is_not_the_same_object() {
    let stored = ssec_object(10);
    let tampered = [
        ssec_object(11),
        with_user_defined(ssec_object(10), &[(crypto::META_IV, "another iv")]),
        with_user_defined(ssec_object(10), &[(crypto::META_ALGORITHM, "another algorithm")]),
        with_user_defined(ssec_object(10), &[(crypto::META_SEALED_KEY_SSEC, "another key")]),
        with_user_defined(ssec_object(10), &[(&format!("{RESERVED_METADATA_PREFIX}compression"), "scheme")]),
    ];
    for incoming in &tampered {
        let (outcome, incoming_reads, stored_reads) = verify(incoming, &stored, b"ciphertext", b"ciphertext").await;
        assert!(is_locked(&outcome.unwrap_err()));
        assert_eq!((incoming_reads.opened(), stored_reads.opened()), (0, 0), "refused on the metadata alone");
    }
}

#[tokio::test]
async fn an_object_whose_actual_size_cannot_be_told_is_not_the_same_object() {
    let unreadable = |object: ObjectInfo| ObjectInfo { actual_size: None, ..with_user_defined(object, &[(&format!("{RESERVED_METADATA_PREFIX}actual-size"), "not a number")]) };
    // Either side.
    assert!(is_locked(&verify(&unreadable(ssec_object(10)), &ssec_object(10), b"c", b"c").await.0.unwrap_err()));
    assert!(is_locked(&verify(&ssec_object(10), &unreadable(ssec_object(10)), b"c", b"c").await.0.unwrap_err()));
}

#[tokio::test]
async fn multipart_customer_key_objects_are_the_same_only_with_the_same_parts() {
    let stored = multipart(&[1024, 2048], "abc-2");
    // Only the ETag of the sender differs: the parts are what counts.
    verify(&multipart(&[1024, 2048], "def-2"), &stored, b"c", b"c").await.0.unwrap();
    // Fewer parts, more parts and the same parts in another order, all of the same total size.
    for different in [multipart(&[3072], "abc-1"), multipart(&[1024, 1024, 1024], "abc-3"), multipart(&[2048, 1024], "abc-2")] {
        let (outcome, incoming_reads, _) = verify(&different, &stored, b"c", b"c").await;
        assert!(is_locked(&outcome.unwrap_err()));
        assert_eq!(incoming_reads.opened(), 0);
    }
    // The part numbers count too.
    let mut renumbered = multipart(&[1024, 2048], "abc-2");
    renumbered.parts[1].number = 5;
    assert!(is_locked(&verify(&renumbered, &stored, b"c", b"c").await.0.unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_staged_copy_sealed_for_a_key_this_site_cannot_unseal_never_opens_its_stage() {
    // A replica of an SSE-S3 object: the stage is readable, but its content is sealed with the site key,
    // and this deployment has no KMS to unseal it. The reader of the stage is therefore never built, and
    // the pipe that was already started for it has to be closed again.
    let mut staged = staged_metadata(ObjectInfo {
        bucket: "bucket".to_owned(),
        name: "object".to_owned(),
        version_id: "11111111-1111-4111-8111-111111111111".to_owned(),
        size: 120,
        parts: vec![ObjectPartInfo { number: 1, size: 120, actual_size: 88, ..Default::default() }],
        user_defined: metadata(&[(crypto::META_SEALED_KEY_S3.to_string(), "sealed-for-the-site-key")]),
        ..Default::default()
    });
    staged.options.replica_lock_reconcile = true;
    staged.file_info = FileInfo {
        size: 120,
        parts: vec![ObjectPartInfo { number: 1, size: 120, ..Default::default() }],
        ..Default::default()
    };

    let error = staged.open().await.err().expect("the stage holds an SSE-S3 object and this site has no KMS to read it");
    assert!(
        s3lite_errkit::has(&error, &s3lite_service_core::cmd::EncryptionError::KMSNotConfigured),
        "the replica is refused where its content is opened, not by a forged reader: {error:#}"
    );
}
