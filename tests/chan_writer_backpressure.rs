//! A slow client must slow a streaming handler down without holding a runtime thread (DOS-79).
//!
//! Go's ResponseWriter.Write blocks the handler goroutine until the client has taken the data. In the port the reply
//! goes through a bounded channel to hyper; a handler that waited for room with a nested `block_on` parked its worker
//! thread, and on a runtime with a single thread nobody was left to drain the channel. `ResponseWriter::WriteAsync`
//! waits for room as a future instead. These tests stream a large body to a slow consumer on a one-worker runtime and
//! on a current_thread runtime (where a thread-blocking wait can never finish), check that other requests are served
//! while the stream is stalled, that every byte arrives in order, and that a client that goes away fails the Write.
#![allow(non_snake_case, non_upper_case_globals)]
use s3lite::internal::http as xhttp;
use s3lite::vendor::context;
use s3lite::vendor::net_http as nh;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const chunkLen: usize = 64 << 10;
const bigChunks: usize = 400; // 25 MiB, far beyond the channel (16 chunks) and the sync queue (8 MiB)

static asyncWriteFailed: AtomicBool = AtomicBool::new(false);

fn chunk(i: usize) -> Vec<u8> {
    vec![(i % 251) as u8; chunkLen]
}

async fn streamAsync(w: &nh::ResponseWriterHandle, n: usize) -> bool {
    for i in 0..n {
        if w.WriteAsync(&chunk(i)).await.is_err() {
            return false;
        }
    }
    true
}

fn streamSync(w: &nh::ResponseWriterHandle, n: usize) {
    for i in 0..n {
        let _ = w.Write(&chunk(i));
    }
}

fn handler() -> nh::Handler {
    nh::HandlerFunc::new(|w: nh::ResponseWriterHandle, r: nh::Request| async move {
        let total = (bigChunks * chunkLen).to_string();
        w.Header().Set("Content-Type", "application/octet-stream");
        match r.URL.Path.as_str() {
            "/async" => {
                w.Header().Set("Content-Length", &total);
                streamAsync(&w, bigChunks).await;
            }
            "/sync" => {
                w.Header().Set("Content-Length", &total);
                streamSync(&w, bigChunks);
            }
            "/endless" => {
                let ok = streamAsync(&w, 1 << 20).await;
                asyncWriteFailed.store(!ok, Ordering::SeqCst);
            }
            _ => {
                let _ = w.Write(b"pong");
            }
        }
    })
}

async fn start(port: u16) -> Arc<xhttp::Server> {
    let mut srv = xhttp::NewServer(vec![format!("127.0.0.1:{}", port)]);
    srv.UseHandler(handler());
    let srv = Arc::new(srv);
    let serve = srv.Init(&context::Background(), |addr: &str, err: &anyhow::Error| panic!("listen {}: {}", addr, err)).await.unwrap();
    tokio::spawn(async move {
        let _ = serve().await;
    });
    srv
}

async fn request(port: u16, path: &str) -> tokio::net::TcpStream {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("GET {} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n", path).as_bytes()).await.unwrap();
    s
}

async fn ping(port: u16) -> Duration {
    let t = Instant::now();
    let mut s = request(port, "/ping").await;
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(20), s.read_to_end(&mut out)).await.expect("ping timed out: the runtime is starved").unwrap();
    assert!(String::from_utf8_lossy(&out).contains("pong"), "ping reply: {:?}", String::from_utf8_lossy(&out));
    t.elapsed()
}

// The reply body of `path`, read slowly (a pause after every read), while /ping is answered in between.
async fn slowRead(port: u16, path: &str) -> Vec<u8> {
    let mut s = request(port, path).await;
    let mut all = Vec::new();
    let mut buf = vec![0u8; chunkLen];
    loop {
        let n = tokio::time::timeout(Duration::from_secs(60), s.read(&mut buf)).await.expect("stream stalled").unwrap();
        if n == 0 {
            break;
        }
        all.extend_from_slice(&buf[..n]);
        if all.len() % (chunkLen * 8) < n {
            tokio::time::sleep(Duration::from_millis(15)).await;
            assert!(ping(port).await < Duration::from_secs(10));
        }
    }
    let head = all.windows(4).position(|x| x == b"\r\n\r\n").expect("no reply head") + 4;
    all.split_off(head)
}

fn assertInOrder(body: &[u8]) {
    assert_eq!(body.len(), bigChunks * chunkLen, "short or long body");
    for (i, c) in body.chunks(chunkLen).enumerate() {
        assert!(c.iter().all(|b| *b == (i % 251) as u8), "chunk {} out of order or corrupted", i);
    }
}

async fn slowConsumerGetsEverything(port: u16) {
    let _srv = start(port).await;
    assertInOrder(&slowRead(port, "/async").await);
    // sync Write callers queue behind the channel (and wait only past the queue limit): same bytes, same order
    assertInOrder(&slowRead(port, "/sync").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn one_worker_slow_consumer_large_response() {
    slowConsumerGetsEverything(20200).await;
}

#[tokio::test(flavor = "current_thread")]
async fn current_thread_slow_consumer_async_write_does_not_deadlock() {
    // only the async path: a thread-blocking wait on this runtime could never be satisfied (the reader is a task too)
    let port = 20201;
    let _srv = start(port).await;
    assertInOrder(&slowRead(port, "/async").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn vanished_client_fails_the_async_write() {
    let port = 20202;
    let _srv = start(port).await;
    asyncWriteFailed.store(false, Ordering::SeqCst);
    let mut s = request(port, "/endless").await;
    let mut buf = vec![0u8; chunkLen];
    let _ = s.read(&mut buf).await.unwrap();
    drop(s);
    let until = Instant::now() + Duration::from_secs(20);
    while !asyncWriteFailed.load(Ordering::SeqCst) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(asyncWriteFailed.load(Ordering::SeqCst), "the handler never saw the broken pipe");
    ping(port).await;
}
