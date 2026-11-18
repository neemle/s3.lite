use crate::NotInitialized;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

struct Node<T: ?Sized> {
    val: Option<Arc<T>>,
    next: OnceLock<Box<Node<T>>>,
}

impl<T: ?Sized> Node<T> {
    const fn new(value: Option<Arc<T>>) -> Self {
        Node { val: value, next: OnceLock::new() }
    }
}

/// A nilable service slot (Go `var globalX *X`).
///
/// The slot is an append-only chain of values: a read is the tail of the chain (one acquire load per link, no lock, no
/// reference count), a write appends a link. A value that was replaced stays allocated until the slot is dropped, which is
/// what lets [`Svc::svc_get`] and `Deref` hand out a plain `&T` without `unsafe`; slots that are replaced while the server
/// runs (configuration reloads) must be read through [`Svc::read`] / [`Svc::clone`], which give the `Arc`, not through `Deref`.
///
/// `read()` / `write()` give the raw `Option<Arc<T>>` for the nil-aware call sites; `Deref` panics with a typed
/// [`NotInitialized`] payload while the slot is empty.
///
/// The accessors added by this crate carry the `svc_` prefix on purpose: a `Svc<T>` derefs to `T`, and an inherent method
/// called `get` or `set` would silently shadow the method of the same name on the service.
pub struct Svc<T: ?Sized> {
    head: Node<T>,
    writers: Mutex<()>,
}

impl<T: ?Sized> Svc<T> {
    pub const fn new() -> Self {
        Svc { head: Node::new(None), writers: Mutex::new(()) }
    }

    /// A slot that already holds `value` (constructor for tests and partial states).
    pub fn with(value: Arc<T>) -> Self {
        let instance = Self::new();
        instance.svc_set(Some(value));
        instance
    }

    fn tail(&self) -> &Node<T> {
        let mut n = &self.head;
        while let Some(next) = n.next.get() {
            n = next;
        }
        n
    }

    /// The raw slot (`None` while unset).
    pub fn read(&self) -> &Option<Arc<T>> {
        &self.tail().val
    }

    /// The raw slot for replacement: assign through the guard (`*svc.write() = Some(x)`); the new value is installed when
    /// the guard is dropped and only if it differs from the current one. Writers exclude each other, readers never wait.
    pub fn write(&self) -> SvcWrite<'_, T> {
        let guard = self.writers.lock().unwrap_or_else(PoisonError::into_inner);
        SvcWrite { svc: self, val: self.read().clone(), _guard: guard }
    }

    /// Install `value` (or clear the slot with `None`).
    pub fn svc_set(&self, value: Option<Arc<T>>) {
        *self.write() = value;
    }

    pub fn is_none(&self) -> bool {
        self.read().is_none()
    }

    pub fn is_some(&self) -> bool {
        self.read().is_some()
    }

    /// The current value (None while unset).
    pub fn as_ref(&self) -> Option<Arc<T>> {
        self.read().clone()
    }

    /// Same as `as_ref` (a copy of the pointer).
    pub fn clone(&self) -> Option<Arc<T>> {
        self.read().clone()
    }

    /// The service, or the typed error while the slot is empty: the entry points that can answer an error use this.
    pub fn svc_get(&self) -> Result<&T, NotInitialized> {
        match self.read() {
            Some(value) => Ok(&**value),
            None => Err(NotInitialized::of::<T>()),
        }
    }

    /// The service as an owned handle, or the typed error.
    pub fn svc_arc(&self) -> Result<Arc<T>, NotInitialized> {
        self.read().clone().ok_or_else(NotInitialized::of::<T>)
    }

    fn svc_append(&self, value: Option<Arc<T>>) {
        let tail = self.tail();
        // writers hold `writers`, so the tail cannot gain a successor in between; losing the race would only drop `val`
        let _ = tail.next.set(Box::new(Node::new(value)));
    }
}

impl<T: ?Sized> Default for Svc<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: ?Sized> Deref for Svc<T> {
    type Target = T;

    /// The service; an empty slot raises [`NotInitialized`] (Go: nil dereference).
    fn deref(&self) -> &T {
        match self.svc_get() {
            Ok(value) => value,
            Err(error) => error.raise(),
        }
    }
}

/// Write access to a [`Svc`]; see [`Svc::write`].
pub struct SvcWrite<'a, T: ?Sized> {
    svc: &'a Svc<T>,
    val: Option<Arc<T>>,
    _guard: MutexGuard<'a, ()>,
}

impl<T: ?Sized> Deref for SvcWrite<'_, T> {
    type Target = Option<Arc<T>>;

    fn deref(&self) -> &Self::Target {
        &self.val
    }
}

impl<T: ?Sized> DerefMut for SvcWrite<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.val
    }
}

impl<T: ?Sized> Drop for SvcWrite<'_, T> {
    fn drop(&mut self) {
        if !same(self.svc.read(), &self.val) {
            self.svc.svc_append(self.val.take());
        }
    }
}

fn same<T: ?Sized>(left: &Option<Arc<T>>, right: &Option<Arc<T>>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(x), Some(y)) => Arc::ptr_eq(x, y),
        _ => false,
    }
}
