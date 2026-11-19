use s3lite_kernel::domain::kernel::bpool::{new_byte_pool_cap, Pool};
use s3lite_testkit::catch_panic;

#[test]
fn byte_pool_get_allocates_zeroed_buffers_of_the_configured_width() {
    let byte_pool_cap = new_byte_pool_cap(4, 100, 128);
    assert_eq!((byte_pool_cap.width(), byte_pool_cap.width_cap()), (100, 128));
    let buffer = byte_pool_cap.get_value();
    assert_eq!(buffer.len(), 100);
    assert!(buffer.iter().all(|x| *x == 0));
    assert_eq!(buffer.capacity(), 128);
    assert_eq!(byte_pool_cap.current_size(), 0);
}

#[test]
fn byte_pool_put_recycles_up_to_its_bound_and_truncates_to_width() {
    let byte_pool_cap = new_byte_pool_cap(2, 64, 64);
    let (first_buffer, second_buffer, third_buffer) = (byte_pool_cap.get_value(), byte_pool_cap.get_value(), byte_pool_cap.get_value());
    byte_pool_cap.put(first_buffer);
    byte_pool_cap.put(second_buffer);
    byte_pool_cap.put(third_buffer); // over the bound: dropped
    assert_eq!(byte_pool_cap.current_size(), 2 * 64);
    // recycled buffers come back out before new ones are made
    let mut fourth_value = byte_pool_cap.get_value();
    assert_eq!(byte_pool_cap.current_size(), 64);
    fourth_value[0] = 9;
    byte_pool_cap.put(fourth_value);
    assert_eq!(byte_pool_cap.current_size(), 2 * 64);
}

#[test]
fn byte_pool_put_ignores_foreign_buffers() {
    let byte_pool_cap = new_byte_pool_cap(2, 64, 128);
    byte_pool_cap.put(Vec::with_capacity(64)); // capacity differs from the cap width
    byte_pool_cap.put(vec![0u8; 3]);
    assert_eq!(byte_pool_cap.current_size(), 0);
}

#[test]
fn byte_pool_populate_prewarms_cap_entries_of_width_w() {
    let byte_pool_cap = new_byte_pool_cap(3, 10, 64);
    byte_pool_cap.populate();
    assert_eq!(byte_pool_cap.current_size(), 3 * 10);
    assert_eq!(byte_pool_cap.get_value().len(), 10);
    assert_eq!(byte_pool_cap.current_size(), 2 * 10);
    // populating a full pool keeps the bound
    byte_pool_cap.populate();
    assert_eq!(byte_pool_cap.current_size(), 3 * 10);
}

#[test]
fn byte_pool_constructor_panics_on_invalid_sizes() {
    assert_eq!(catch_panic(|| new_byte_pool_cap(1, 1, 0)).err().unwrap(), "total buffer capacity must be provided");
    assert_eq!(catch_panic(|| new_byte_pool_cap(1, 1, -5)).err().unwrap(), "total buffer capacity must be provided");
    assert_eq!(catch_panic(|| new_byte_pool_cap(1, 1, 63)).err().unwrap(), "buffer capped with smaller than 64 bytes is not supported");
    assert_eq!(catch_panic(|| new_byte_pool_cap(1, 65, 64)).err().unwrap(), "minimum buffer length cannot be > capacity of the buffer");
    // boundary: width == capacity is fine
    assert!(catch_panic(|| new_byte_pool_cap(1, 64, 64)).is_ok());
}

#[test]
fn generic_pool_uses_new_when_empty_and_reuses_put_values() {
    let pool: Pool<Vec<u8>> = Pool { new: Some(Box::new(|| vec![7u8; 2])), items: Default::default() };
    assert_eq!(pool.get_value(), vec![7, 7]);
    pool.put(vec![1]);
    pool.put(vec![2]);
    // LIFO
    assert_eq!(pool.get_value(), vec![2]);
    assert_eq!(pool.get_value(), vec![1]);
    assert_eq!(pool.get_value(), vec![7, 7]);
}

#[test]
fn generic_pool_without_new_hands_out_the_default_value() {
    let pool: Pool<Vec<u8>> = Pool::default();
    assert_eq!(pool.get_value(), Vec::<u8>::new());
    pool.put(vec![1]);
    assert_eq!(pool.get_value(), vec![1]);
}
