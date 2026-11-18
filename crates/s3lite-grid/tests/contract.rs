//! Public-API contract of s3lite-grid: the handler id table, handler registration, the payload codec macros as a
//! downstream crate uses them, and payload decoding of corrupt input.
//!
//! The wire formats themselves are pinned byte for byte in grid_wire.rs / grid_transport.rs; this file pins what a
//! service crate relies on when it registers a handler or a payload type on the transport.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::*;
use s3lite_testkit::catch_panic;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// payload types of a service crate, registered with the exported macros (the orphan rule lets a crate implement the
// grid's `RoundTripper` for its own types)
// ---------------------------------------------------------------------------

/// A type without a msgp codec yet: rmp-serde named maps.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SerdePayload {
    name: String,
    n: u32,
}
s3lite_grid::impl_round_tripper_serde!(SerdePayload);

/// A type with a hand written msgp codec as inherent methods (what the generated `*_gen.rs` files provide).
#[derive(Clone, Debug, Default, PartialEq)]
struct MsgpPayload {
    flag: bool,
}

impl MsgpPayload {
    fn marshal_msg(&self, mut bytes: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        bytes.push(0x81); // fixmap(1)
        bytes.push(0xa4); // fixstr(4)
        bytes.extend_from_slice(b"flag");
        bytes.push(if self.flag { 0xc3 } else { 0xc2 });
        Ok(bytes)
    }

    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> anyhow::Result<&'a [u8]> {
        if bytes.len() < 7 || bytes[0] != 0x81 || bytes[1] != 0xa4 || &bytes[2..6] != b"flag" {
            anyhow::bail!("bad MsgpPayload header");
        }
        self.flag = match bytes[6] {
            0xc2 => false,
            0xc3 => true,
            x => anyhow::bail!("bad bool marker {x:#x}"),
        };
        Ok(&bytes[7..])
    }
}
s3lite_grid::impl_round_tripper_msgp!(MsgpPayload);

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

// ---------------------------------------------------------------------------
// handler ids and registration
// ---------------------------------------------------------------------------

/// The stringer table of Go's `HandlerID` (internal/grid/handlers_string.go), index = wire id.
const HANDLER_NAMES: [&str; 82] = [
    "handlerInvalid", "LockLock", "LockRLock", "LockUnlock", "LockRUnlock", "LockRefresh", "LockForceUnlock", "WalkDir",
    "StatVol", "DiskInfo", "NSScanner", "ReadXL", "ReadVersion", "DeleteFile", "DeleteVersion", "UpdateMetadata",
    "WriteMetadata", "CheckParts", "RenameData", "RenameFile", "ReadAll", "ServerVerify", "Trace", "Listen",
    "DeleteBucketMetadata", "LoadBucketMetadata", "ReloadSiteReplicationConfig", "ReloadPoolMeta", "StopRebalance", "LoadRebalanceMeta", "LoadTransitionTierConfig", "DeletePolicy",
    "LoadPolicy", "LoadPolicyMapping", "DeleteServiceAccount", "LoadServiceAccount", "DeleteUser", "LoadUser", "LoadGroup", "HealBucket",
    "MakeBucket", "HeadBucket", "DeleteBucket", "GetMetrics", "GetResourceMetrics", "GetMemInfo", "GetProcInfo", "GetOSInfo",
    "GetPartitions", "GetNetInfo", "GetCPUs", "ServerInfo", "GetSysConfig", "GetSysServices", "GetSysErrors", "GetAllBucketStats",
    "GetBucketStats", "GetSRMetrics", "GetPeerMetrics", "GetMetacacheListing", "UpdateMetacacheListing", "GetPeerBucketMetrics", "StorageInfo", "ConsoleLog",
    "ListDir", "GetLocks", "BackgroundHealStatus", "GetLastDayTierStats", "SignalService", "GetBandwidth", "WriteAll", "ListBuckets",
    "RenameDataInline", "RenameData2", "CheckParts2", "RenamePart", "ClearUploadID", "CheckParts3", "RestoreCapability", "handlerTest",
    "handlerTest2", "handlerLast",
];

#[test]
fn handler_ids_are_the_frozen_wire_numbers_and_print_their_go_names() {
    assert_eq!(HANDLER_NAMES.len() as u8, HANDLER_LAST.0 + 1);
    for (i, name) in HANDLER_NAMES.iter().enumerate() {
        assert_eq!(HandlerID(i as u8).string(), *name, "id {i}");
        assert_eq!(format!("{}", HandlerID(i as u8)), *name);
    }
    // the ids the other nodes (and the Go build) use for the first and the last real handler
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
    let m = grid.managers[0].clone();
    let echo: SingleHandlerFn = Arc::new(|p: Vec<u8>| (Some(p), None));

    // invalid ids
    for id in [HANDLER_INVALID, HANDLER_LAST, HandlerID(255)] {
        let error = m.register_single_handler(id, echo.clone(), &[]).unwrap_err();
        assert!(error.to_string().contains("unknown mux handler"), "{}", error);
    }

    // a real id registers once
    m.register_single_handler(HANDLER_STAT_VOL, echo.clone(), &[]).unwrap();
    let error = m.register_single_handler(HANDLER_STAT_VOL, echo.clone(), &[]).unwrap_err();
    assert!(error.to_string().contains("mux handler already exists"), "{}", error);
    assert!(error.to_string().contains("StatVol"), "{}", error);

    // the same id on sub-routes: distinct sub-routes coexist, the same one twice is a duplicate
    m.register_single_handler(HANDLER_READ_ALL, echo.clone(), &["pool0", "set1"]).unwrap();
    m.register_single_handler(HANDLER_READ_ALL, echo.clone(), &["pool0", "set2"]).unwrap();
    let error = m.register_single_handler(HANDLER_READ_ALL, echo.clone(), &["pool0", "set1"]).unwrap_err();
    assert!(error.to_string().contains("mux handler already exists") && error.to_string().contains("pool0/set1"), "{}", error);

    // test handlers may be re-registered (the grid tests rely on it)
    m.register_single_handler(HANDLER_TEST, echo.clone(), &[]).unwrap();
    m.register_single_handler(HANDLER_TEST, echo.clone(), &[]).unwrap();

    // streaming handlers follow the same rules
    let stream = || StreamHandler {
        handle: Arc::new(|_ctx: Ctx, _p: Vec<u8>, _in, _out| Box::pin(async { None })),
        subroute: String::new(),
        out_capacity: 1,
        in_capacity: 1,
    };
    m.register_streaming_handler(HANDLER_TRACE, stream()).unwrap();
    let error = m.register_streaming_handler(HANDLER_TRACE, stream()).unwrap_err();
    assert!(error.to_string().contains("mux handler already exists"), "{}", error);
    let error = m.register_streaming_handler(HANDLER_LAST, stream()).unwrap_err();
    assert!(error.to_string().contains("unknown mux handler"), "{}", error);
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unregistered_handler_is_refused_by_the_remote_and_the_connection_survives() {
    let grid = setup_test_grid(2).await.unwrap();
    let (local, remote) = (grid.managers[0].clone(), grid.managers[1].clone());
    remote.register_single_handler(HANDLER_TEST, Arc::new(|p: Vec<u8>| (Some(p), None)), &[]).unwrap();
    let conn = local.connection(&grid.hosts[1]).unwrap();
    conn.wait_for_connect(Ctx::background()).await.unwrap();

    // nobody registered StatVol on the remote: it answers with Go's text (the id's stringer name is part of it)
    let error = conn.request(Ctx::background(), HANDLER_STAT_VOL, b"x").await.unwrap_err();
    assert_eq!(error.to_string(), "Invalid Handler for type: StatVol");
    assert!(s3lite_errkit::find::<_, RemoteErr>(&error).is_some(), "{error:?}");

    // a stream needs the handler on the caller too (it takes its channel capacities from its own manager): refused
    // locally as an unknown handler, and (registered locally only) by the remote at connect or on the first response
    match conn.new_stream(Ctx::background(), HANDLER_TRACE, b"x").await {
        Err(e) => assert!(e.to_string().contains("unknown mux handler"), "{}", e),
        Ok(_) => panic!("a stream to a handler nobody registered must not open"),
    }
    let stream = || StreamHandler {
        handle: Arc::new(|_ctx: Ctx, _p: Vec<u8>, _in, _out| Box::pin(async { None })),
        subroute: String::new(),
        out_capacity: 1,
        in_capacity: 1,
    };
    local.register_streaming_handler(HANDLER_TRACE, stream()).unwrap();
    match conn.new_stream(Ctx::background(), HANDLER_TRACE, b"x").await {
        Err(e) => assert!(e.to_string().contains("Invalid Handler"), "{}", e),
        Ok(mut s) => {
            if let Some(mut r) = s.responses.recv().await {
                let e = r.err.take().expect("an error response");
                assert!(e.to_string().contains("Invalid Handler"), "{}", e);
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
    let full = T::default().marshal_msg(Vec::new()).unwrap_or_else(|e| panic!("{name}: default does not encode: {e}"));
    // the encoding of the default value reads back and consumes everything
    let mut back = T::default();
    let rest = back.unmarshal_msg(&full).unwrap_or_else(|e| panic!("{name}: own encoding does not decode: {e}"));
    assert!(rest.is_empty(), "{}: {} bytes left over", name, rest.len());
    assert_eq!(back.marshal_msg(Vec::new()).unwrap(), full, "{name}: decode/encode is not a fixed point");

    // every strict prefix is an error or a complete value, never a panic
    for n in 0..full.len() {
        let r = catch_panic(|| T::default().unmarshal_msg(&full[..n]).map(<[u8]>::len));
        assert!(r.is_ok(), "{}: prefix {} panicked: {:?}", name, n, r.err());
    }
    // every single byte replaced by a few hostile values
    for i in 0..full.len() {
        for v in [0x00u8, 0xc1, 0xdd, 0xff] {
            let mut m = full.clone();
            m[i] = v;
            let r = catch_panic(|| T::default().unmarshal_msg(&m).map(<[u8]>::len));
            assert!(r.is_ok(), "{}: byte {} = {:#x} panicked: {:?}", name, i, v, r.err());
        }
    }
    // inputs that are not msgp maps at all
    for junk in [&b""[..], &b"\xc1"[..], &b"\xdf\xff\xff\xff\xff"[..], &b"\x92\x01"[..], &b"\xa3abc"[..]] {
        let r = catch_panic(|| T::default().unmarshal_msg(junk).map(<[u8]>::len));
        assert!(r.is_ok(), "{}: junk {:02x?} panicked: {:?}", name, junk, r.err());
    }
}

macro_rules! each_registered_payload {
    ($f:ident) => {{
        use s3lite_types::cmd as t;
        $f::<t::BucketStats>("BucketStats");
        $f::<t::BucketStatsMap>("BucketStatsMap");
        $f::<t::bucket_options::BucketOptions>("BucketOptions");
        $f::<t::CheckPartsHandlerParams>("CheckPartsHandlerParams");
        $f::<t::CheckPartsResp>("CheckPartsResp");
        $f::<t::DeleteFileHandlerParams>("DeleteFileHandlerParams");
        $f::<t::DeleteVersionHandlerParams>("DeleteVersionHandlerParams");
        $f::<t::DiskInfo>("DiskInfo");
        $f::<t::DiskInfoOptions>("DiskInfoOptions");
        $f::<t::FileInfo>("FileInfo");
        $f::<t::ListDirResult>("ListDirResult");
        $f::<t::MetadataHandlerParams>("MetadataHandlerParams");
        $f::<t::RawFileInfo>("RawFileInfo");
        $f::<t::ReadAllHandlerParams>("ReadAllHandlerParams");
        $f::<t::RenameDataHandlerParams>("RenameDataHandlerParams");
        $f::<t::RenameDataInlineHandlerParams>("RenameDataInlineHandlerParams");
        $f::<t::RenameDataResp>("RenameDataResp");
        $f::<t::RenameFileHandlerParams>("RenameFileHandlerParams");
        $f::<t::RenamePartHandlerParams>("RenamePartHandlerParams");
        $f::<t::VolInfo>("VolInfo");
        $f::<t::WriteAllHandlerParams>("WriteAllHandlerParams");
        $f::<s3lite_rpc_proto::cmd::NsScannerOptions>("nsScannerOptions");
        $f::<s3lite_rpc_proto::cmd::NsScannerResp>("nsScannerResp");
        $f::<MSS>("MSS");
        $f::<Bytes>("Bytes");
        $f::<URLValues>("URLValues");
        $f::<NoPayload>("NoPayload");
    }};
}

#[test]
fn registered_payload_types_survive_corrupt_input() {
    each_registered_payload!(corrupt_input_never_panics);
}

#[test]
fn lock_payloads_of_dsync_are_registered_as_named_maps() {
    use s3lite_dsync::{LockArgs, LockResp};
    let args = LockArgs { uid: "u1".into(), resources: vec!["bucket/obj".into()], owner: "node1".into(), source: "src".into(), quorum: Some(3) };
    let b = RoundTripper::marshal_msg(&args, Vec::new()).unwrap();
    // map of 5 entries (UID, Resources, Owner, Source, Quorum), keys are the Go field names
    assert_eq!(b[0], 0x85, "{b:02x?}");
    assert!(b.windows(3).any(|w| w == b"UID"));
    let mut back = LockArgs::default();
    assert!(RoundTripper::unmarshal_msg(&mut back, &b).unwrap().is_empty());
    assert_eq!(back.uid, "u1");
    assert_eq!(back.resources, vec!["bucket/obj".to_string()]);
    assert_eq!(back.quorum, Some(3));

    let response = LockResp { code: 1, err: "boom".into() };
    let b = RoundTripper::marshal_msg(&response, Vec::new()).unwrap();
    assert_eq!(b[0], 0x82, "{b:02x?}");
    let mut back = LockResp::default();
    assert!(RoundTripper::unmarshal_msg(&mut back, &b).unwrap().is_empty());
    assert_eq!(back.err, "boom");
    corrupt_input_never_panics::<LockArgs>("LockArgs");
    corrupt_input_never_panics::<LockResp>("LockResp");
}
