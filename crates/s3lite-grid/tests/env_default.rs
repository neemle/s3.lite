//! The byte buffers of the transport and the default deadline of a single request: the behaviour of the Go build
//! (the Go package-level `GetByteBuffer` / `PutByteBuffer` function variables are plain pool operations here).
use s3lite_grid::internal::grid::*;
use std::time::Duration;

#[test]
fn the_defaults_are_the_pool_and_the_sixty_second_deadline() {
    assert_eq!(DEFAULT_SINGLE_REQUEST_TIMEOUT, Duration::from_mins(1));

    // get: a length 0 buffer, whatever the pool holds
    let mut b = get_byte_buffer();
    assert!(b.is_empty());
    b.extend_from_slice(b"dirty");
    let cap = b.capacity();
    put_byte_buffer(b);
    assert!(get_byte_buffer().is_empty(), "a recycled buffer comes back cleared");

    // GetByteBufferCap honours the requested capacity at every size class
    for want in [0usize, 100, DEFAULT_BUFFER_SIZE, DEFAULT_BUFFER_SIZE + 1, BIGGER_BUF_MIN, MAX_BUFFER_SIZE, MAX_BUFFER_SIZE + 1, 1 << 20] {
        let b = get_byte_buffer_cap(want);
        assert!(b.is_empty(), "want {want}");
        assert!(b.capacity() >= want, "want {}, got {}", want, b.capacity());
        put_byte_buffer(b);
    }
    assert!(cap >= 5);
}
