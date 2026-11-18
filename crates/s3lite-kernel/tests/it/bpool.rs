use s3lite_kernel::domain::kernel::bpool::{new_byte_pool_cap, Pool};
use s3lite_testkit::catch_panic;

#[test]
fn byte_pool_get_allocates_zeroed_buffers_of_the_configured_width() {
    let p = new_byte_pool_cap(4, 100, 128);
    assert_eq!((p.width(), p.width_cap()), (100, 128));
    let b = p.get_value();
    assert_eq!(b.len(), 100);
    assert!(b.iter().all(|x| *x == 0));
    assert_eq!(b.capacity(), 128);
    assert_eq!(p.current_size(), 0);
}

#[test]
fn byte_pool_put_recycles_up_to_its_bound_and_truncates_to_width() {
    let p = new_byte_pool_cap(2, 64, 64);
    let (a, b, c) = (p.get_value(), p.get_value(), p.get_value());
    p.put(a);
    p.put(b);
    p.put(c); // over the bound: dropped
    assert_eq!(p.current_size(), 2 * 64);
    // recycled buffers come back out before new ones are made
    let mut d = p.get_value();
    assert_eq!(p.current_size(), 64);
    d[0] = 9;
    p.put(d);
    assert_eq!(p.current_size(), 2 * 64);
}

#[test]
fn byte_pool_put_ignores_foreign_buffers() {
    let p = new_byte_pool_cap(2, 64, 128);
    p.put(Vec::with_capacity(64)); // capacity differs from the cap width
    p.put(vec![0u8; 3]);
    assert_eq!(p.current_size(), 0);
}

#[test]
fn byte_pool_populate_prewarms_cap_entries_of_width_w() {
    let p = new_byte_pool_cap(3, 10, 64);
    p.populate();
    assert_eq!(p.current_size(), 3 * 10);
    assert_eq!(p.get_value().len(), 10);
    assert_eq!(p.current_size(), 2 * 10);
    // populating a full pool keeps the bound
    p.populate();
    assert_eq!(p.current_size(), 3 * 10);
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
    let p: Pool<Vec<u8>> = Pool { new: Some(Box::new(|| vec![7u8; 2])), items: Default::default() };
    assert_eq!(p.get_value(), vec![7, 7]);
    p.put(vec![1]);
    p.put(vec![2]);
    // LIFO
    assert_eq!(p.get_value(), vec![2]);
    assert_eq!(p.get_value(), vec![1]);
    assert_eq!(p.get_value(), vec![7, 7]);
}

#[test]
fn generic_pool_without_new_hands_out_the_default_value() {
    let p: Pool<Vec<u8>> = Pool::default();
    assert_eq!(p.get_value(), Vec::<u8>::new());
    p.put(vec![1]);
    assert_eq!(p.get_value(), vec![1]);
}
