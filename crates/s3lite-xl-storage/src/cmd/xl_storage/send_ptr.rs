
// SendPtr wraps a raw pointer so it can be moved into 'static + Send closures (see moveToTrash).
// TODO(port): Go closures capture `s` freely; here the pointee is guaranteed alive by the awaited call.
pub(crate) struct SendPtr<T>(pub *const T);

unsafe impl<T> Send for SendPtr<T> {}

unsafe impl<T> Sync for SendPtr<T> {}

impl<T> SendPtr<T> {
pub fn get(&self) -> &T {
        unsafe { &*self.0 }
    }
}
