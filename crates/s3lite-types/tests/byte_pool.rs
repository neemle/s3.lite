//! The byte buffer pool is process wide: this test owns the process, so it sees what it put in and nothing else.
use s3lite_types::cmd::byte_pool::{
    BIGGER_BUF_MAX, BIGGER_BUF_MIN, DEFAULT_BUFFER_SIZE, MAX_BUFFER_SIZE, MIN_BUFFER_SIZE,
    get_byte_buffer, get_byte_buffer_cap, put_byte_buffer,
};

#[test]
fn buffers_are_recycled_by_their_size_and_never_too_small() {
    let first = get_byte_buffer_cap(10);
    assert!(first.is_empty() && first.capacity() >= DEFAULT_BUFFER_SIZE, "a small request gets a default buffer");
    put_byte_buffer(first);

    // a recycled buffer that is too small for the request goes back and a bigger one is made
    put_byte_buffer(Vec::with_capacity(MIN_BUFFER_SIZE + 500));
    let wanted = DEFAULT_BUFFER_SIZE - 100;
    let bigger = get_byte_buffer_cap(wanted);
    assert!(bigger.is_empty() && bigger.capacity() >= wanted);

    // the pool of the big buffers holds a buffer that is too small as well
    let large = get_byte_buffer_cap(BIGGER_BUF_MIN + 100);
    assert!(large.capacity() >= BIGGER_BUF_MIN + 100);
    put_byte_buffer(Vec::with_capacity(BIGGER_BUF_MIN));
    let larger = get_byte_buffer_cap(BIGGER_BUF_MAX - 100);
    assert!(larger.is_empty() && larger.capacity() >= BIGGER_BUF_MAX - 100);
    assert!(get_byte_buffer_cap(MAX_BUFFER_SIZE + 1).capacity() > MAX_BUFFER_SIZE, "beyond the largest pooled size it is allocated");

    // what is too small or too large is dropped
    put_byte_buffer(Vec::with_capacity(MIN_BUFFER_SIZE - 1));
    put_byte_buffer(Vec::with_capacity(BIGGER_BUF_MAX));
    put_byte_buffer(larger);
    put_byte_buffer(large);
    assert!(get_byte_buffer().is_empty());
}
