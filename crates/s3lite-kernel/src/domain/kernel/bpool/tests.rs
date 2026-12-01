use super::{new_byte_pool_cap, Pool};

#[test]
fn incompatible_pool_dimensions_fail_before_any_buffers_are_allocated() {
    for (width, capacity, message) in [
        (64, 0, "total buffer capacity must be provided"),
        (32, 32, "buffer capped with smaller than 64 bytes is not supported"),
        (128, 64, "minimum buffer length cannot be > capacity of the buffer"),
    ] {
        let panic = std::panic::catch_unwind(|| new_byte_pool_cap(1, width, capacity)).err().expect("invalid dimensions");
        assert_eq!(crate::panics::panic_message(&*panic), message);
    }
}

#[test]
fn a_prefilled_pool_reuses_its_allocation_and_discards_surplus_or_wrong_capacities() {
    let pool = new_byte_pool_cap(1, 96, 128);
    pool.populate();
    assert_eq!((pool.width(), pool.width_cap(), pool.current_size()), (96, 128, 96));
    let original = pool.get_value();
    let allocated_later = pool.get_value();
    assert_ne!(original.as_ptr(), allocated_later.as_ptr());
    assert_eq!(allocated_later, vec![0; 96]);

    pool.put(Vec::with_capacity(64));
    assert_eq!(pool.current_size(), 0);
    let original_address = original.as_ptr();
    pool.put(original);
    pool.put(allocated_later);
    assert_eq!(pool.current_size(), 96);
    let recycled = pool.get_value();
    assert_eq!(recycled.as_ptr(), original_address);
}

#[test]
fn a_typed_pool_prefers_recycled_buffers_and_uses_its_constructor_when_empty() {
    let optional: Pool<Option<Vec<u8>>> = Pool::default();
    assert_eq!(optional.get_value(), None);
    let reusable = Pool { new: Some(Box::new(|| Vec::<u8>::with_capacity(1024))), items: Default::default() };
    let mut scratch = reusable.get_value();
    assert_eq!(scratch.capacity(), 1024);
    scratch.extend_from_slice(b"buffer");
    reusable.put(scratch);
    assert_eq!(reusable.get_value(), b"buffer");
    assert!(reusable.get_value().is_empty());
}
