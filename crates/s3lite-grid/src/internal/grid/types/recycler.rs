
// tinylib/msgp helpers -> `rmp` crate (see msgp_* helpers at the bottom of this file)

// Recycler will override the internal reuse in typed handlers.
// When this is supported, the handler will not do internal pooling of objects,
// call Recycle() when the object is no longer needed.
// The recycler should handle nil pointers.
pub trait Recycler {
    fn recycle(&mut self);
}
