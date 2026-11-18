//! A tiny HTTP server that runs as a task of the test's own runtime. With `start_paused` the runtime clock only moves
//! when every task waits, so a test can wait through minutes of the code under test without a real delay, and the
//! server answers in the same event loop turn (the thread based server of `http.rs` would race the clock).
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// What the server does with a request once its head has arrived.
#[derive(Clone, Copy)]
pub enum Behaviour {
    /// answers `200` with an empty body
    Ok,
    /// accepts the connection and never answers
    Silent,
}

pub struct AsyncServer {
    base: String,
    requests: Arc<AtomicUsize>,
    accepting: tokio::task::JoinHandle<()>,
}

impl AsyncServer {
    pub async fn start(behaviour: Behaviour) -> AsyncServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let requests = Arc::new(AtomicUsize::new(0));
        let counted = requests.clone();
        let accepting = tokio::spawn(async move {
            while let Ok((mut connection, _)) = listener.accept().await {
                let counted = counted.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        match connection.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => head.extend_from_slice(&chunk[..read]),
                        }
                    }
                    counted.fetch_add(1, Ordering::SeqCst);
                    match behaviour {
                        Behaviour::Ok => {
                            let _ = connection.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                        Behaviour::Silent => std::future::pending::<()>().await,
                    }
                });
            }
        });
        AsyncServer { base, requests, accepting }
    }

    pub fn base(&self) -> String {
        self.base.clone()
    }

    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    /// Stops listening: later connections are refused.
    pub async fn stop(self) {
        self.accepting.abort();
        let _ = self.accepting.await;
    }
}
