use super::super::*;
use s3lite_testkit::catch_panic;

#[test]
fn zero_length_block_is_empty_and_aligned() {
    let b = AlignedBuf::new(0);
    assert_eq!(b.len(), 0);
    assert!(b.is_empty());
    assert_eq!(b.as_ptr() as usize % 4096, 0, "even the dangling pointer is 4096 aligned");
}

#[test]
fn block_is_zeroed_and_aligned() {
    for len in [1usize, 512, 4096, 4097, 1 << 20] {
        let b = AlignedBuf::new(len);
        assert_eq!(b.len(), len);
        assert_eq!(b.as_ptr() as usize % 4096, 0, "len {len}");
        assert!(b.iter().all(|&x| x == 0), "len {len} must be zeroed");
    }
}

#[test]
fn block_is_writable_through_deref_mut() {
    let mut b = aligned_block(8192);
    b[0] = 1;
    b[8191] = 2;
    b[100..104].copy_from_slice(&[9, 8, 7, 6]);
    assert_eq!((b[0], b[8191]), (1, 2));
    assert_eq!(&b[100..104], &[9, 8, 7, 6]);
    assert_eq!(b.iter().filter(|&&x| x != 0).count(), 6);
}

#[test]
fn clone_copies_the_bytes_into_a_new_aligned_block() {
    let mut a = AlignedBuf::new(4096);
    a.iter_mut().enumerate().for_each(|(i, x)| *x = (i % 251) as u8);
    let b = a.clone();
    assert_eq!(&a[..], &b[..]);
    assert_ne!(a.as_ptr(), b.as_ptr(), "a clone owns its own allocation");
    assert_eq!(b.as_ptr() as usize % 4096, 0);
    a[0] = 255;
    assert_eq!(b[0], 0, "writes to the original do not show in the clone");
    assert_eq!(AlignedBuf::new(0).len(), 0);
}

#[test]
fn default_is_the_empty_block() {
    assert_eq!(AlignedBuf::default().len(), 0);
}

#[test]
fn debug_names_the_length() {
    assert_eq!(format!("{:?}", AlignedBuf::new(12)), "AlignedBuf(12 bytes)");
    assert_eq!(format!("{:?}", AlignedBuf::default()), "AlignedBuf(0 bytes)");
}

#[test]
fn block_can_move_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AlignedBuf>();
    let mut b = AlignedBuf::new(4096);
    b[7] = 7;
    let sum = std::thread::spawn(move || b.iter().map(|&x| x as u32).sum::<u32>()).join().unwrap();
    assert_eq!(sum, 7);
}

#[test]
fn impossible_size_panics_with_the_layout_message() {
    let r = catch_panic(|| AlignedBuf::new(usize::MAX));
    let message = r.expect_err("a size no layout can describe must panic");
    assert!(message.contains("aligned block layout"), "unexpected panic message: {message}");
}
