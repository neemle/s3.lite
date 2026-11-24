use super::*;
use s3lite_types::reloc::api_errors::APIError;

fn reply_of(status: i32) -> ProxiedReply {
    proxy_error_reply(&Ctx::background(), APIError { code: "SlowDown".into(), http_status_code: status, ..Default::default() }, "/bucket/key")
}

#[test]
fn the_reply_of_a_failed_proxying_asks_a_client_that_was_throttled_to_wait_and_keeps_a_sane_status() {
    for status in [503, 429] {
        let reply = reply_of(status);
        assert_eq!(reply.status, status);
        assert_eq!(reply.headers.get(::http::header::RETRY_AFTER).map(|value| value.as_bytes()), Some(&b"60"[..]), "{status}");
    }
    let plain = reply_of(404);
    assert_eq!(plain.status, 404);
    assert!(plain.headers.get(::http::header::RETRY_AFTER).is_none());
    assert_eq!(reply_of(0).status, 500, "a status that is no HTTP status is a server error");
    assert!(String::from_utf8_lossy(&plain.body).contains("<Error>"));
}
