use super::*;

#[test]
fn the_empty_block_is_the_default_and_has_no_bytes() {
    let block = AlignedBuf::default();
    assert!(block.is_empty());
    assert_eq!(AlignedBuf::new(0).len(), 0);
}

#[test]
fn a_block_is_zeroed_of_the_requested_length_and_aligned() {
    for len in [1, 4095, 4096, 4097, 8192, 1 << 20] {
        let block = AlignedBuf::new(len);
        assert_eq!(block.len(), len);
        assert_eq!(block.as_ptr() as usize % 4096, 0, "length {len}");
        assert!(block.iter().all(|&byte| byte == 0));
    }
}

#[test]
fn a_block_is_writable_through_deref_mut_and_keeps_what_was_written() {
    let mut block = AlignedBuf::new(5000);
    block[0] = 1;
    block[4999] = 2;
    block[4096..4100].copy_from_slice(b"tail");
    assert_eq!((block[0], block[4999], &block[4096..4100]), (1, 2, &b"tail"[..]));
}

#[test]
fn the_public_aligned_block_accepts_an_unrounded_length() {
    let mut block = crate::disk::aligned_block(4097);
    assert_eq!(block.len(), 4097);
    assert_eq!(block.as_ptr() as usize % 4096, 0);
    assert!(block.iter().all(|byte| *byte == 0));
    block[4096] = 7;
    assert_eq!(block[4096], 7);
}

#[test]
fn a_block_moves_across_threads() {
    let mut block = AlignedBuf::new(4096);
    block[7] = 7;
    let sum = std::thread::spawn(move || block.iter().map(|&byte| u32::from(byte)).sum::<u32>()).join().unwrap();
    assert_eq!(sum, 7);
}
