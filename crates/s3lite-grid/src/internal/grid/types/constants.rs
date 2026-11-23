use std::collections::HashMap;
use std::sync::LazyLock;
use crate::internal::bpool;

// TODO(port): assumes bpool::Pool::<T>::new(fn() -> T) with Get()/Put(T)
pub(crate) static MSS_POOL: LazyLock<bpool::Pool<HashMap<String, String>>> = LazyLock::new(|| {
    bpool::Pool { new: Some(Box::new(|| HashMap::with_capacity(5))), ..Default::default() }
});

pub(crate) static URL_VALUES_POOL: LazyLock<bpool::Pool<HashMap<String, Vec<String>>>> = LazyLock::new(|| {
    bpool::Pool { new: Some(Box::new(|| HashMap::with_capacity(10))), ..Default::default() }
});

// ---------------------------------------------------------------------------
// Rust-side support for tinylib/msgp and net/url used above (no Go counterpart).
// TODO(port): replace with a shared msgp helper module once one exists.
// ---------------------------------------------------------------------------
pub(crate) const MSGP_NIL_SIZE: usize = 1;

pub(crate) const MSGP_MAP_HEADER_SIZE: usize = 5;

pub(crate) const MSGP_ARRAY_HEADER_SIZE: usize = 5;

pub(crate) const MSGP_STRING_PREFIX_SIZE: usize = 5;
