use super::*;
use axum::body::Body;
use http_body_util::BodyExt;
use s3lite_services::cmd::RequestsPool;

#[tokio::test]
async fn the_slot_is_held_until_the_body_ended() {
    let pool = RequestsPool::new(2);
    let permit = pool.sem.clone().acquire_owned().await.unwrap();
    let chunks = futures::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from("ab")), Ok(bytes::Bytes::from("cd"))]);
    let resp = hold_until_sent(Response::new(Body::from_stream(chunks)), permit);
    assert_eq!(pool.len(), 1);
    let mut body = resp.into_body();
    body.frame().await.unwrap().unwrap();
    assert_eq!(pool.len(), 1, "the body is not over yet");
    while body.frame().await.is_some() {}
    assert_eq!(pool.len(), 0, "the slot went back with the end of the body");
}

#[tokio::test]
async fn a_dropped_response_gives_the_slot_back() {
    let pool = RequestsPool::new(1);
    let permit = pool.sem.clone().acquire_owned().await.unwrap();
    let resp = hold_until_sent(Response::new(Body::from("x")), permit);
    assert_eq!(pool.len(), 1);
    drop(resp);
    assert_eq!(pool.len(), 0);
}

#[test]
fn the_limit_headers_say_how_many_slots_are_free() {
    let mut resp = Response::new(Body::empty());
    limit_headers(&mut resp, 8, 3);
    assert_eq!(resp.headers()["x-ratelimit-limit"], "8");
    assert_eq!(resp.headers()["x-ratelimit-remaining"], "5");
}
