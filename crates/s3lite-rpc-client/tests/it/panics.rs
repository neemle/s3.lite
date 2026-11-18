//! Panic paths: what the clients do with corrupt peer data, missing pieces and a panicking environment hook.
use crate::common::*;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::cmd::*;
use s3lite_testkit::catch_panic;
use s3lite_types::cmd::FileInfo;
use std::cell::Cell;

thread_local! {
    /// While set, the test environment's token function panics (on the thread of the current-thread test runtime).
    pub static PANIC_IN_TOKEN: Cell<bool> = const { Cell::new(false) };
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

#[test]
fn corrupt_or_truncated_msgp_payloads_are_errors_never_panics() {
    let valid = msgp_marshal(&FileInfo::default()).unwrap();
    assert!(
        msgp_decode_bytes::<FileInfo>(&valid).is_ok(),
        "the round trip itself works"
    );
    for cut in 0..valid.len() {
        let r = catch_panic(|| msgp_decode_bytes::<FileInfo>(&valid[..cut]));
        assert!(
            r.is_ok(),
            "a payload cut at {cut} of {} bytes panicked: {:?}",
            valid.len(),
            r.err()
        );
    }
}

#[test]
fn every_single_byte_mutation_of_a_payload_decodes_or_errors_without_panicking() {
    let valid = msgp_marshal(&FileInfo::default()).unwrap();
    for i in 0..valid.len() {
        for flip in [0x00u8, 0xff, 0x80, 0xc0, 0xdd] {
            let mut bad = valid.clone();
            bad[i] = flip;
            let r = catch_panic(|| msgp_decode_bytes::<FileInfo>(&bad));
            assert!(r.is_ok(), "byte {i} set to {flip:#x} panicked: {:?}", r.err());
        }
    }
}

#[test]
fn a_lock_client_without_a_connection_is_offline_and_every_call_is_an_error() {
    let lock = LockRESTClient { connection: None };
    let r = catch_panic(|| {
        assert!(!lock.is_online());
        assert_eq!(lock.string(), "");
        assert!(lock.close().is_ok());
        assert!(!lock.is_local());
        let args = s3lite_dsync::LockArgs::default();
        let ctx = tokio_util::sync::CancellationToken::new();
        block_on(async { lock.lock_exclusive(ctx, args).await.unwrap_err().to_string() })
    });
    let error = r.expect("no panic");
    assert!(!error.is_empty(), "a call without a connection reports why it failed");
}

#[tokio::test]
async fn a_panicking_token_function_unwinds_to_the_caller_and_leaves_the_client_usable() {
    let server = FakeServer::start(|_| Reply::ok(b"")).await;
    let c = storage_client(&server, "/data/disk1", false).await;
    let ctx = Ctx::background();

    PANIC_IN_TOKEN.with(|p| p.set(true));
    let call = c.append_file(&ctx, "v".into(), "p".into(), vec![1]);
    let r = futures::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(call)).await;
    PANIC_IN_TOKEN.with(|p| p.set(false));
    assert!(r.is_err(), "the panic of the user hook reaches the caller of the call");

    c.append_file(&ctx, "v".into(), "p".into(), vec![1])
        .await
        .expect("the client is not poisoned");
    assert!(c.rest_client.is_online());
}
