use super::*;

#[test]
fn the_free_helpers_copy_and_report_readable_bytes() {
    let mut destination = [0u8; 3];
    assert_eq!(copy(&mut destination, b"abcdef"), 3);
    assert_eq!(&destination, b"abc");
    assert_eq!(copy(&mut destination, b"z"), 1);
    assert_eq!(&destination, b"zbc");
    assert_eq!(copy(&mut [], b"abc"), 0);
}

#[test]
fn an_error_other_than_eof_sticks_and_a_soft_error_is_not_stored() {
    let rb = new(2);
    {
        let mut guard = rb.mu.lock();
        assert_eq!(rb.set_err_locked(&mut guard, Some(ERR_IS_FULL)), Some(ERR_IS_FULL));
        assert!(guard.err.is_none(), "soft errors are only returned");
        assert_eq!(rb.set_err_locked(&mut guard, None), None);
        rb.set_err_locked(&mut guard, Some(RbErr::Other("first".into())));
        assert_eq!(rb.set_err_locked(&mut guard, Some(RbErr::Other("second".into()))), Some(RbErr::Other("first".into())));
    }
    assert_eq!(rb.read_err(None), Some(RbErr::Other("first".into())));
}
