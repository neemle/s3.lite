use super::*;
use bytes::Bytes;
use futures::StreamExt as _;
use s3lite_http::internal::handlers::{Forwarder, new_forwarder};
use s3lite_services::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc, oneshot};

const PATIENCE: Duration = Duration::from_secs(20);

async fn serve(router: axum::Router) -> (String, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    ("http".to_string(), address)
}

fn call_of(request: &Request) -> Call {
    let call = Call::begin(Box::leak(Box::new(AppState::new())), request);
    let forwarder = new_forwarder(Forwarder { pass_host: true, ..Default::default() });
    *call.state.infra.forwarder.write() = Some(Arc::new(forwarder));
    call
}

/// A body that ends only after `go` fired: a relay that waits for the whole of it never gets there on its own.
fn held_open(go: oneshot::Receiver<()>) -> Body {
    let first = futures::stream::once(async { Ok::<_, std::io::Error>(Bytes::from_static(b"first|")) });
    let rest = futures::stream::once(async move {
        go.await.map_err(std::io::Error::other)?;
        Ok(Bytes::from_static(b"last"))
    });
    Body::from_stream(first.chain(rest))
}

#[tokio::test]
async fn a_part_reaches_the_peer_while_the_client_is_still_sending_it() {
    let (arrived, first_chunk) = mpsc::channel::<Bytes>(1);
    let peer = serve(axum::Router::new().fallback(move |request: Request| {
        let arrived = arrived.clone();
        async move {
            let length = request.headers()["content-length"].to_str().unwrap().to_string();
            let mut chunks = request.into_body().into_data_stream();
            let mut received = chunks.next().await.unwrap().unwrap().to_vec();
            arrived.send(Bytes::from(received.clone())).await.unwrap();
            while let Some(chunk) = chunks.next().await {
                received.extend_from_slice(&chunk.unwrap());
            }
            format!("{length}:{}", String::from_utf8(received).unwrap())
        }
    }))
    .await;
    let (go, held) = oneshot::channel();
    let request = Request::builder()
        .method(http::Method::PUT)
        .uri("/bucket/object?partNumber=1&uploadId=u")
        .header("content-length", "10")
        .body(held_open(held))
        .unwrap();
    let call = call_of(&request);

    let mut first_chunk = first_chunk;
    let release = async move {
        let seen = first_chunk.recv().await.unwrap();
        go.send(()).unwrap();
        seen
    };
    let (response, seen) = tokio::time::timeout(PATIENCE, async { tokio::join!(forward(&call, request, &peer), release) })
        .await
        .expect("the peer must see the start of the part before its end exists");

    assert_eq!(seen, "first|");
    let answer = axum::body::to_bytes(response.into_body(), 1024).await.unwrap();
    assert_eq!(answer, "10:first|last");
}

#[tokio::test]
async fn the_peers_answer_reaches_the_client_while_the_peer_is_still_sending_it() {
    let (go, held) = oneshot::channel::<()>();
    let held = Arc::new(Mutex::new(Some(held)));
    let peer = serve(axum::Router::new().fallback(move || {
        let held = held.clone();
        async move {
            let go = held.lock().await.take().unwrap();
            ([("content-length", "10")], held_open(go))
        }
    }))
    .await;
    let request = Request::builder().uri("/bucket/object?uploadId=u").body(Body::empty()).unwrap();
    let call = call_of(&request);

    let response = tokio::time::timeout(PATIENCE, forward(&call, request, &peer))
        .await
        .expect("the head of the answer must not wait for the end of its body");
    assert_eq!(response.headers()["content-length"], "10");
    let mut chunks = response.into_body().into_data_stream();
    let first = tokio::time::timeout(PATIENCE, chunks.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(first, "first|");
    go.send(()).unwrap();
    assert_eq!(chunks.next().await.unwrap().unwrap(), "last");
    assert!(chunks.next().await.is_none());
}
