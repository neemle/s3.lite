//! vendor shim `sync_atomic` (owner: G1) -- stand-in for Go's `sync/atomic` typed atomics
//! (atomic.Int32/Int64/Uint32/Uint64/Bool/Pointer[T]/Value) with Go method names.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use arc_swap::ArcSwapOption;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};

macro_rules! go_atomic_int {
    ($name:ident, $std:ty, $prim:ty) => {
        /// Go atomic integer type.
        #[derive(Default, Debug)]
        pub struct $name($std);

        impl $name {
            pub const fn new(v: $prim) -> Self {
                Self(<$std>::new(v))
            }
            pub fn Load(&self) -> $prim {
                self.0.load(Ordering::SeqCst)
            }
            pub fn Store(&self, v: $prim) {
                self.0.store(v, Ordering::SeqCst)
            }
            /// Add atomically adds delta and returns the new value.
            pub fn Add(&self, delta: $prim) -> $prim {
                self.0.fetch_add(delta, Ordering::SeqCst).wrapping_add(delta)
            }
            pub fn Swap(&self, new: $prim) -> $prim {
                self.0.swap(new, Ordering::SeqCst)
            }
            pub fn CompareAndSwap(&self, old: $prim, new: $prim) -> bool {
                self.0.compare_exchange(old, new, Ordering::SeqCst, Ordering::SeqCst).is_ok()
            }
            pub fn And(&self, mask: $prim) -> $prim {
                self.0.fetch_and(mask, Ordering::SeqCst)
            }
            pub fn Or(&self, mask: $prim) -> $prim {
                self.0.fetch_or(mask, Ordering::SeqCst)
            }
        }

        impl Clone for $name {
            fn clone(&self) -> Self {
                Self::new(self.Load())
            }
        }
    };
}

go_atomic_int!(Int32, AtomicI32, i32);
go_atomic_int!(Int64, AtomicI64, i64);
go_atomic_int!(Uint32, AtomicU32, u32);
go_atomic_int!(Uint64, AtomicU64, u64);
go_atomic_int!(Uintptr, AtomicUsize, usize);

/// Bool is an atomic boolean value.
#[derive(Default, Debug)]
pub struct Bool(AtomicBool);

impl Bool {
    pub const fn new(v: bool) -> Self {
        Self(AtomicBool::new(v))
    }
    pub fn Load(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    pub fn Store(&self, v: bool) {
        self.0.store(v, Ordering::SeqCst)
    }
    pub fn Swap(&self, new: bool) -> bool {
        self.0.swap(new, Ordering::SeqCst)
    }
    pub fn CompareAndSwap(&self, old: bool, new: bool) -> bool {
        self.0.compare_exchange(old, new, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

impl Clone for Bool {
    fn clone(&self) -> Self {
        Self::new(self.Load())
    }
}

/// Loaded is the result of Pointer::Load: a possibly-nil *T.
/// It derefs to T (panics on nil, like a Go nil-pointer dereference) so `p.Load().Method()` works;
/// use `.unwrap()` / `.is_some()` / `.is_none()` / `.into_option()` for nil checks.
#[derive(Debug)]
pub struct Loaded<T>(pub Option<Arc<T>>);

impl<T> Loaded<T> {
    pub fn is_some(&self) -> bool {
        self.0.is_some()
    }
    pub fn is_none(&self) -> bool {
        self.0.is_none()
    }
    /// Go `p == nil`.
    pub fn IsNil(&self) -> bool {
        self.0.is_none()
    }
    pub fn unwrap(self) -> Arc<T> {
        self.0.expect("nil pointer dereference")
    }
    pub fn expect(self, msg: &str) -> Arc<T> {
        self.0.expect(msg)
    }
    pub fn into_option(self) -> Option<Arc<T>> {
        self.0
    }
    pub fn as_ref(&self) -> Option<&Arc<T>> {
        self.0.as_ref()
    }
}

impl<T> Clone for Loaded<T> {
    fn clone(&self) -> Self {
        Loaded(self.0.clone())
    }
}

impl<T> std::ops::Deref for Loaded<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0.as_ref().expect("nil pointer dereference")
    }
}

impl<T> From<Loaded<T>> for Option<Arc<T>> {
    fn from(l: Loaded<T>) -> Self {
        l.0
    }
}

impl<T> IntoIterator for Loaded<T> {
    type Item = Arc<T>;
    type IntoIter = std::option::IntoIter<Arc<T>>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// Pointer is an atomic pointer of type *T (atomic.Pointer[T]); the zero value is a nil pointer.
pub struct Pointer<T> {
    inner: ArcSwapOption<T>,
}

impl<T> Default for Pointer<T> {
    fn default() -> Self {
        Self { inner: ArcSwapOption::from(None) }
    }
}

impl<T> std::fmt::Debug for Pointer<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pointer(nil={})", self.inner.load().is_none())
    }
}

impl<T> Pointer<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load atomically loads and returns the value stored in x (nil-able, see Loaded).
    pub fn Load(&self) -> Loaded<T> {
        Loaded(self.inner.load_full())
    }

    /// load_full - Option form of Load for callers that match on nil explicitly.
    pub fn load_full(&self) -> Option<Arc<T>> {
        self.inner.load_full()
    }

    /// Store atomically stores val into x.
    pub fn Store<V: Into<Arc<T>>>(&self, val: V) {
        self.inner.store(Some(val.into()));
    }

    /// StoreNil stores a nil pointer (Go: x.Store(nil)).
    pub fn StoreNil(&self) {
        self.inner.store(None);
    }

    /// Swap atomically stores new into x and returns the previous value.
    pub fn Swap<V: Into<Arc<T>>>(&self, new: V) -> Loaded<T> {
        Loaded(self.inner.swap(Some(new.into())))
    }

    /// CompareAndSwap executes the compare-and-swap operation for x (pointer identity).
    pub fn CompareAndSwap(&self, old: Option<&Arc<T>>, new: Arc<T>) -> bool {
        let cur = self.inner.load_full();
        let same = match (&cur, old) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same {
            return false;
        }
        let prev = self.inner.compare_and_swap(&cur, Some(new));
        match (&*prev, &cur) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Value provides an atomic load and store of a consistently typed value.
pub struct Value<T> {
    inner: ArcSwapOption<T>,
}

impl<T> Default for Value<T> {
    fn default() -> Self {
        Self { inner: ArcSwapOption::from(None) }
    }
}

impl<T> Value<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load returns the value set by the most recent Store. It returns None if there has been no call to Store.
    pub fn Load(&self) -> Option<Arc<T>> {
        self.inner.load_full()
    }

    /// Store sets the value of the Value to val.
    pub fn Store(&self, val: T) {
        self.inner.store(Some(Arc::new(val)));
    }

    /// Swap stores new into Value and returns the previous value.
    pub fn Swap(&self, new: T) -> Option<Arc<T>> {
        self.inner.swap(Some(Arc::new(new)))
    }
}
