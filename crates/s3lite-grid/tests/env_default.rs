//! `GridEnv` before anything is installed: the defaults are the behaviour of the Go build (this binary never calls
//! `set_env`; process-wide state needs its own test binary, see env_install_once.rs and env_installed.rs).
use s3lite_grid::internal::grid::*;
use std::time::Duration;

#[test]
fn the_default_environment_is_the_pool_and_the_sixty_second_deadline() {
    assert_eq!(env().single_request_timeout(), Duration::from_secs(60));
    assert_eq!(env().single_request_timeout(), defaultSingleRequestTimeout);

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
