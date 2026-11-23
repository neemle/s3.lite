//! The byte buffers of the transport and the default deadline of a single request: the behaviour of the Go build
//! (the Go package-level `GetByteBuffer` / `PutByteBuffer` function variables are plain pool operations here).
use s3lite_grid::internal::grid::DEFAULT_SINGLE_REQUEST_TIMEOUT;
use s3lite_types::cmd::byte_pool::{
    BIGGER_BUF_MIN, DEFAULT_BUFFER_SIZE, MAX_BUFFER_SIZE, get_byte_buffer, get_byte_buffer_cap,
    put_byte_buffer,
};
use base64::Engine as _;
use std::time::Duration;

#[test]
fn the_defaults_are_the_pool_and_the_sixty_second_deadline() {
    assert_eq!(DEFAULT_SINGLE_REQUEST_TIMEOUT, Duration::from_mins(1));

    // get: a length 0 buffer, whatever the pool holds
    let mut second_buffer = get_byte_buffer();
    assert!(second_buffer.is_empty());
    second_buffer.extend_from_slice(b"dirty");
    let cap = second_buffer.capacity();
    put_byte_buffer(second_buffer);
    assert!(get_byte_buffer().is_empty(), "a recycled buffer comes back cleared");

    // GetByteBufferCap honours the requested capacity at every size class
    for want in [0usize, 100, DEFAULT_BUFFER_SIZE, DEFAULT_BUFFER_SIZE + 1, BIGGER_BUF_MIN, MAX_BUFFER_SIZE, MAX_BUFFER_SIZE + 1, 1 << 20] {
        let second_buffer = get_byte_buffer_cap(want);
        assert!(second_buffer.is_empty(), "want {want}");
        assert!(second_buffer.capacity() >= want, "want {}, got {}", want, second_buffer.capacity());
        put_byte_buffer(second_buffer);
    }
    assert!(cap >= 5);
}
