//! The byte buffers of the transport and the default deadline of a single request: the behaviour of the Go build
//! (the Go package-level `GetByteBuffer` / `PutByteBuffer` function variables are plain pool operations here).
use s3lite_grid::internal::grid::*;
use std::time::Duration;

#[test]
fn the_defaults_are_the_pool_and_the_sixty_second_deadline() {
    assert_eq!(defaultSingleRequestTimeout, Duration::from_secs(60));

    // get: a length 0 buffer, whatever the pool holds
    let mut b = GetByteBuffer();
    assert!(b.is_empty());
    b.extend_from_slice(b"dirty");
    let cap = b.capacity();
    PutByteBuffer(b);
    assert!(GetByteBuffer().is_empty(), "a recycled buffer comes back cleared");

    // GetByteBufferCap honours the requested capacity at every size class
    for want in [0usize, 100, defaultBufferSize, defaultBufferSize + 1, biggerBufMin, maxBufferSize, maxBufferSize + 1, 1 << 20] {
        let b = GetByteBufferCap(want);
        assert!(b.is_empty(), "want {}", want);
        assert!(b.capacity() >= want, "want {}, got {}", want, b.capacity());
        PutByteBuffer(b);
    }
    assert!(cap >= 5);
}
