//! `GridEnv` installed: the transport really asks the environment (byte buffers and the deadline of a single request
//! that carries none). Own test binary because the environment is process-wide and installed once.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

struct CountingEnv {
    gets: AtomicUsize,
    puts: AtomicUsize,
}

impl GridEnv for CountingEnv {
    fn get_byte_buffer(&self) -> Vec<u8> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        Vec::with_capacity(64)
    }
    fn put_byte_buffer(&self, _b: Vec<u8>) {
        self.puts.fetch_add(1, Ordering::SeqCst);
    }
    // an already expired deadline: a request without a deadline of its own can only fail, which makes the use of this
    // value observable without racing a timer
    fn single_request_timeout(&self) -> Duration {
        Duration::from_nanos(1)
    }
}

static ENV: CountingEnv = CountingEnv { gets: AtomicUsize::new(0), puts: AtomicUsize::new(0) };

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_transport_uses_the_installed_buffers_and_the_installed_request_deadline() {
    assert!(set_env(&ENV));

    let grid = SetupTestGrid(2).await.unwrap();
    let (local, remote) = (grid.Managers[0].clone(), grid.Managers[1].clone());
    remote.RegisterSingleHandler(handlerTest, Arc::new(|p: Vec<u8>| (Some(p), None)), &[]).unwrap();
    let conn = local.Connection(&grid.Hosts[1]).unwrap();
    conn.WaitForConnect(Ctx::background()).await.unwrap();

    // no deadline on the context: the installed environment decides (here: already expired)
    let started = std::time::Instant::now();
    let err = conn.Request(Ctx::background(), handlerTest, b"no deadline").await.unwrap_err();
    assert!(err.to_string().contains("deadline exceeded"), "{}", err);
    assert!(started.elapsed() < Duration::from_secs(5), "the 60 s default was used: {:?}", started.elapsed());

    // a deadline of the caller's own is never replaced by the environment's
    let ok = conn.Request(Ctx::background().with_timeout(Duration::from_secs(20)), handlerTest, b"own deadline").await.unwrap();
    assert_eq!(ok, b"own deadline");

    // the buffers of the requests went through the installed hooks
    assert!(ENV.gets.load(Ordering::SeqCst) > 0, "get_byte_buffer was never asked");
    assert!(ENV.puts.load(Ordering::SeqCst) > 0, "put_byte_buffer was never asked");
    assert_eq!(GetByteBuffer().capacity(), 64, "GetByteBuffer is the environment's");
    grid.Cleanup();
}
