use super::*;

#[test]
fn the_free_helpers_copy_and_report_readable_bytes() {
    let mut dst = [0u8; 3];
    assert_eq!(copy(&mut dst, b"abcdef"), 3);
    assert_eq!(&dst, b"abc");
    assert_eq!(copy(&mut dst, b"z"), 1);
    assert_eq!(&dst, b"zbc");
    assert_eq!(copy(&mut [], b"abc"), 0);
}

#[test]
fn an_error_other_than_eof_sticks_and_a_soft_error_is_not_stored() {
    let rb = New(2);
    {
        let mut g = rb.mu.lock();
        assert_eq!(rb.setErrLocked(&mut g, Some(ErrIsFull)), Some(ErrIsFull));
        assert!(g.err.is_none(), "soft errors are only returned");
        assert_eq!(rb.setErrLocked(&mut g, None), None);
        rb.setErrLocked(&mut g, Some(RbErr::Other("first".into())));
        assert_eq!(rb.setErrLocked(&mut g, Some(RbErr::Other("second".into()))), Some(RbErr::Other("first".into())));
    }
    assert_eq!(rb.readErr(None), Some(RbErr::Other("first".into())));
}
