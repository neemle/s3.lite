use crate::internal::grid::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::catch_panic;
use std::sync::Arc;
use crate::contract_tests::serde_payload::SerdePayload;
use crate::contract_tests::msgp_payload::MsgpPayload;
use crate::contract_tests::constants::HANDLER_NAMES;

fn serde_handler() -> SingleHandler<SerdePayload, SerdePayload> {
    new_single_handler::<SerdePayload, SerdePayload>(HANDLER_TEST, Arc::new(SerdePayload::default), Arc::new(SerdePayload::default))
}

fn msgp_handler() -> SingleHandler<MsgpPayload, MsgpPayload> {
    new_single_handler::<MsgpPayload, MsgpPayload>(HANDLER_TEST2, Arc::new(MsgpPayload::default), Arc::new(MsgpPayload::default))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn typed_handlers_carry_payloads_registered_with_the_exported_macros() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    serde_handler()
        .register_handler(&remote, Arc::new(|request: &mut SerdePayload| (SerdePayload { name: format!("{}!", request.name), n: request.n + 1 }, None)), &[])
        .unwrap();
    msgp_handler().register_handler(&remote, Arc::new(|request: &mut MsgpPayload| (MsgpPayload { flag: !request.flag }, None)), &[]).unwrap();

    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let got = serde_handler().call(Ctx::background(), Some(&*conn), SerdePayload { name: "grid".into(), n: 41 }).await.unwrap();
    assert_eq!(got, SerdePayload { name: "grid!".into(), n: 42 });
    let got = msgp_handler().call(Ctx::background(), Some(&*conn), MsgpPayload { flag: false }).await.unwrap();
    assert_eq!(got, MsgpPayload { flag: true });
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handler_error_reaches_the_caller_with_its_text() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    serde_handler().register_handler(&remote, Arc::new(|_req: &mut SerdePayload| (SerdePayload::default(), Some(RemoteErr("disk offline".into())))), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    let error = serde_handler().call(Ctx::background(), Some(&*conn), SerdePayload::default()).await.unwrap_err();
    assert_eq!(error.to_string(), "disk offline");
    // the connection is fine: a second call answers the same way
    let error = serde_handler().call(Ctx::background(), Some(&*conn), SerdePayload::default()).await.unwrap_err();
    assert_eq!(error.to_string(), "disk offline");
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_corrupt_request_payload_is_a_remote_error_and_the_node_keeps_serving() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    msgp_handler().register_handler(&remote, Arc::new(|req: &mut MsgpPayload| (req.clone(), None)), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();
    for junk in [&b""[..], &b"\xc1"[..], &b"\x81\xa4flag\x01"[..], &b"\xdd\xff\xff\xff\xff"[..]] {
        let error = conn.request(Ctx::background(), HANDLER_TEST2, junk).await.unwrap_err();
        assert!(error.to_string().contains("MsgpPayload") || !error.to_string().is_empty(), "{}", error);
        assert!(s3lite_errkit::find::<_, RemoteErr>(&error).is_some(), "decode failures come back as RemoteErr: {error:?}");
    }
    let ok = msgp_handler().call(Ctx::background(), Some(&*conn), MsgpPayload { flag: true }).await.unwrap();
    assert!(ok.flag);
    grid.cleanup();
}

#[test]
fn handler_ids_are_the_frozen_wire_numbers_and_print_their_reference_names() {
    assert_eq!(HANDLER_NAMES.len() as u8, HANDLER_LAST.0 + 1);
    for (i, name) in HANDLER_NAMES.iter().enumerate() {
        assert_eq!(HandlerID(i as u8).string(), *name, "id {i}");
        assert_eq!(format!("{}", HandlerID(i as u8)), *name);
    }
    // the ids the other nodes (and the reference build) use for the first and the last real handler
    assert_eq!(HANDLER_LOCK_LOCK.0, 1);
    assert_eq!(HANDLER_RESTORE_CAPABILITY.0, 78);
    // out of the table: the stringer fallback, not a panic
    assert_eq!(HandlerID(200).string(), "HandlerID(200)");
}

#[test]
fn only_ids_between_invalid_and_last_are_valid_and_two_of_them_are_test_handlers() {
    assert!(!HANDLER_INVALID.valid());
    assert!(!HANDLER_LAST.valid());
    assert!(!HandlerID(255).valid());
    assert!(HANDLER_LOCK_LOCK.valid());
    assert!(HANDLER_RESTORE_CAPABILITY.valid());
    assert!(HANDLER_TEST.valid() && HANDLER_TEST.is_test_handler());
    assert!(HANDLER_TEST2.valid() && HANDLER_TEST2.is_test_handler());
    assert!(!HANDLER_RESTORE_CAPABILITY.is_test_handler());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn registration_rejects_unknown_ids_and_duplicates_but_allows_distinct_subroutes() {
    let grid = setup_test_grid(2).await.unwrap();
    let manager = grid.managers[0].clone();
    let echo: SingleHandlerFn = Arc::new(|payload: Vec<u8>| (Some(payload), None));

    // invalid ids
    for id in [HANDLER_INVALID, HANDLER_LAST, HandlerID(255)] {
        let error = manager.register_single_handler(id, echo.clone(), &[]).unwrap_err();
        assert!(error.to_string().contains("unknown mux handler"), "{}", error);
    }

    // a real id registers once
    manager.register_single_handler(HANDLER_STAT_VOL, echo.clone(), &[]).unwrap();
    let error = manager.register_single_handler(HANDLER_STAT_VOL, echo.clone(), &[]).unwrap_err();
    assert!(error.to_string().contains("mux handler already exists"), "{}", error);
    assert!(error.to_string().contains("StatVol"), "{}", error);

    // the same id on sub-routes: distinct sub-routes coexist, the same one twice is a duplicate
    manager.register_single_handler(HANDLER_READ_ALL, echo.clone(), &["pool0", "set1"]).unwrap();
    manager.register_single_handler(HANDLER_READ_ALL, echo.clone(), &["pool0", "set2"]).unwrap();
    let error = manager.register_single_handler(HANDLER_READ_ALL, echo.clone(), &["pool0", "set1"]).unwrap_err();
    assert!(error.to_string().contains("mux handler already exists") && error.to_string().contains("pool0/set1"), "{}", error);

    // test handlers may be re-registered (the grid tests rely on it)
    manager.register_single_handler(HANDLER_TEST, echo.clone(), &[]).unwrap();
    manager.register_single_handler(HANDLER_TEST, echo.clone(), &[]).unwrap();

    // streaming handlers follow the same rules
    let stream = || StreamHandler {
        handle: Arc::new(|_ctx: Ctx, _p: Vec<u8>, _out| Box::pin(async { None })),
        subroute: String::new(),
        out_capacity: 1,
    };
    manager.register_streaming_handler(HANDLER_TRACE, stream()).unwrap();
    let error = manager.register_streaming_handler(HANDLER_TRACE, stream()).unwrap_err();
    assert!(error.to_string().contains("mux handler already exists"), "{}", error);
    let error = manager.register_streaming_handler(HANDLER_LAST, stream()).unwrap_err();
    assert!(error.to_string().contains("unknown mux handler"), "{}", error);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unregistered_handler_is_refused_by_the_remote_and_the_connection_survives() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    remote.register_single_handler(HANDLER_TEST, Arc::new(|payload: Vec<u8>| (Some(payload), None)), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    // nobody registered StatVol on the remote: it answers with the reference's text (the id's stringer name is
    // part of it)
    let error = conn.request(Ctx::background(), HANDLER_STAT_VOL, b"x").await.unwrap_err();
    assert_eq!(error.to_string(), "Invalid Handler for type: StatVol");
    assert!(s3lite_errkit::find::<_, RemoteErr>(&error).is_some(), "{error:?}");

    // a stream needs the handler on the caller too (it takes its channel capacities from its own manager): refused
    // locally as an unknown handler, and (registered locally only) by the remote at connect or on the first response
    match conn.new_stream(Ctx::background(), HANDLER_TRACE, b"x").await {
        Err(open_error) => assert!(open_error.to_string().contains("unknown mux handler"), "{}", open_error),
        Ok(_) => panic!("a stream to a handler nobody registered must not open"),
    }
    let stream = || StreamHandler {
        handle: Arc::new(|_ctx: Ctx, _p: Vec<u8>, _out| Box::pin(async { None })),
        subroute: String::new(),
        out_capacity: 1,
    };
    local.register_streaming_handler(HANDLER_TRACE, stream()).unwrap();
    match conn.new_stream(Ctx::background(), HANDLER_TRACE, b"x").await {
        Err(open_error) => assert!(open_error.to_string().contains("Invalid Handler"), "{}", open_error),
        Ok(mut opened_stream) => {
            if let Some(mut recv) = opened_stream.responses.recv().await {
                let open_error = recv.err.take().expect("an error response");
                assert!(open_error.to_string().contains("Invalid Handler"), "{}", open_error);
            }
        }
    }

    // still serving
    let ok = conn.request(Ctx::background(), HANDLER_TEST, b"still here").await.unwrap();
    assert_eq!(ok, b"still here");
    grid.cleanup();
}

// ---------------------------------------------------------------------------
// the payload types the crate registers itself: corrupt input is an Err (or a shorter read), never a panic
// ---------------------------------------------------------------------------

fn corrupt_input_never_panics<T: RoundTripper>(name: &str) {
    let full = T::default().marshal_msg(Vec::new()).unwrap_or_else(|error| panic!("{name}: default does not encode: {error}"));
    // the encoding of the default value reads back and consumes everything
    let mut back = T::default();
    let rest = back.unmarshal_msg(&full).unwrap_or_else(|error| panic!("{name}: own encoding does not decode: {error}"));
    assert!(rest.is_empty(), "{}: {} bytes left over", name, rest.len());
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), full, "{name}: decode/encode is not a fixed point");

    // every strict prefix is an error or a complete value, never a panic
    for n in 0..full.len() {
        let outcome = catch_panic(|| T::default().unmarshal_msg(&full[..n]).map(<[u8]>::len));
        assert!(outcome.is_ok(), "{}: prefix {} panicked: {:?}", name, n, outcome.err());
    }
    // every single byte replaced by a few hostile values
    for i in 0..full.len() {
        for byte in [0x00u8, 0xc1, 0xdd, 0xff] {
            let mut test_full = full.clone();
            test_full[i] = byte;
            let outcome = catch_panic(|| T::default().unmarshal_msg(&test_full).map(<[u8]>::len));
            assert!(outcome.is_ok(), "{}: byte {} = {:#x} panicked: {:?}", name, i, byte, outcome.err());
        }
    }
    // inputs that are not msgp maps at all
    for junk in [&b""[..], &b"\xc1"[..], &b"\xdf\xff\xff\xff\xff"[..], &b"\x92\x01"[..], &b"\xa3abc"[..]] {
        let outcome = catch_panic(|| T::default().unmarshal_msg(junk).map(<[u8]>::len));
        assert!(outcome.is_ok(), "{}: junk {:02x?} panicked: {:?}", name, junk, outcome.err());
    }
}

#[test]
fn registered_payload_types_survive_corrupt_input() {
    each_registered_payload!(corrupt_input_never_panics);
}

#[test]
fn lock_payloads_of_dsync_are_registered_as_named_maps() {
    use s3lite_dsync::{LockArgs, LockResp};
    let args = LockArgs { uid: "u1".into(), resources: vec!["bucket/obj".into()], owner: "node1".into(), source: "src".into(), quorum: Some(3) };
    let encoded = RoundTripper::marshal_msg(&args, Vec::new()).unwrap();
    // map of 5 entries (UID, Resources, Owner, Source, Quorum), keys are the field names
    assert_eq!(encoded[0], 0x85, "{encoded:02x?}");
    assert!(encoded.windows(3).any(|w| w == b"UID"));
    let mut back = LockArgs::default();
    assert!(RoundTripper::unmarshal_msg(&mut back, &encoded).unwrap().is_empty());
    assert_eq!(back.uid, "u1");
    assert_eq!(back.resources, vec!["bucket/obj".to_string()]);
    assert_eq!(back.quorum, Some(3));

    let response = LockResp { code: 1, err: "boom".into() };
    let encoded = RoundTripper::marshal_msg(&response, Vec::new()).unwrap();
    assert_eq!(encoded[0], 0x82, "{encoded:02x?}");
    let mut back = LockResp::default();
    assert!(RoundTripper::unmarshal_msg(&mut back, &encoded).unwrap().is_empty());
    assert_eq!(back.err, "boom");
    corrupt_input_never_panics::<LockArgs>("LockArgs");
    corrupt_input_never_panics::<LockResp>("LockResp");
}
