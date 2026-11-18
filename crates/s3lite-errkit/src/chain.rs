use std::error::Error as StdError;

type DynErr<'a> = &'a (dyn StdError + 'static);

/// Anything an error chain can be read from: `anyhow::Error`, `io::Error`, trait objects, references, boxes,
/// and `Option`s of those (`None` has no chain).
pub trait ErrSource {
    fn root(&self) -> Option<DynErr<'_>>;
}

impl ErrSource for anyhow::Error {
    fn root(&self) -> Option<DynErr<'_>> {
        Some(&**self)
    }
}

impl ErrSource for std::io::Error {
    fn root(&self) -> Option<DynErr<'_>> {
        Some(self)
    }
}

impl ErrSource for crate::Shared {
    fn root(&self) -> Option<DynErr<'_>> {
        Some(self)
    }
}

impl ErrSource for dyn StdError + Send + Sync + 'static {
    fn root(&self) -> Option<DynErr<'_>> {
        Some(self)
    }
}

impl ErrSource for dyn StdError + 'static {
    fn root(&self) -> Option<DynErr<'_>> {
        Some(self)
    }
}

impl<T: ErrSource + ?Sized> ErrSource for &T {
    fn root(&self) -> Option<DynErr<'_>> {
        (**self).root()
    }
}

impl<T: ErrSource + ?Sized> ErrSource for Box<T> {
    fn root(&self) -> Option<DynErr<'_>> {
        (**self).root()
    }
}

impl<T: ErrSource> ErrSource for Option<T> {
    fn root(&self) -> Option<DynErr<'_>> {
        self.as_ref().and_then(|error| error.root())
    }
}

/// Visits `root`, its `source()` chain, the members of every [`crate::ErrorSet`], the error inside every
/// [`crate::Shared`] and the payload of every `io::Error` met on the way (depth first); stops as soon as `visit` returns true.
fn each<'a>(root: DynErr<'a>, visit: &mut dyn FnMut(DynErr<'a>) -> bool) -> bool {
    let mut current = Some(root);
    while let Some(error) = current {
        if visit(error) {
            return true;
        }
        if let Some(set) = error.downcast_ref::<crate::ErrorSet>()
            && set.members().iter().any(|member| each(&**member, visit)) {
                return true;
            }
        if let Some(shared) = error.downcast_ref::<crate::Shared>()
            && each(shared.inner(), visit) {
                return true;
            }
        let payload = error.downcast_ref::<std::io::Error>().and_then(|io_error| io_error.get_ref());
        if payload.is_some_and(|inner| each(inner, visit)) {
            return true;
        }
        current = error.source();
    }
    false
}

/// The first error of type `T` on the chain of `err` (sources, set members, `io::Error` payloads), depth first.
pub fn find<E: ErrSource + ?Sized, T: StdError + 'static>(error: &E) -> Option<&T> {
    let mut found = None;
    if let Some(root) = error.root() {
        each(root, &mut |cause| {
            found = cause.downcast_ref::<T>();
            found.is_some()
        });
    }
    found
}

/// Does the chain of `err` hold an error equal to `target` (same type, equal value)?
pub fn has<E: ErrSource + ?Sized, T: StdError + PartialEq + 'static>(error: &E, target: &T) -> bool {
    error.root().is_some_and(|root| each(root, &mut |cause| cause.downcast_ref::<T>() == Some(target)))
}

/// Does the chain of `err` hold an `io::Error` of `kind` (`NotFound` for "does not exist", `PermissionDenied`, ...)?
pub fn has_io_kind<E: ErrSource + ?Sized>(err: &E, kind: std::io::ErrorKind) -> bool {
    err.root().is_some_and(|root| each(root, &mut |cause| cause.downcast_ref::<std::io::Error>().is_some_and(|io_error| io_error.kind() == kind)))
}

/// Does any element of the chain of `err` (sources, set members, `io::Error` payloads) satisfy `pred`?
pub fn has_where<E: ErrSource + ?Sized>(error: &E, pred: impl Fn(&(dyn StdError + 'static)) -> bool) -> bool {
    error.root().is_some_and(|root| each(root, &mut |cause| pred(cause)))
}

/// Does the chain of `err` hold an OS error with this raw code (`ENOENT`, `ENOTDIR`, ...)?
pub fn has_os_error<E: ErrSource + ?Sized>(error: &E, code: i32) -> bool {
    has_io_where(error, |io_error| io_error.raw_os_error() == Some(code))
}

/// Does the chain of `err` hold an `io::Error` for which `pred` is true?
pub fn has_io_where<E: ErrSource + ?Sized>(err: &E, pred: impl Fn(&std::io::Error) -> bool) -> bool {
    err.root().is_some_and(|root| each(root, &mut |cause| cause.downcast_ref::<std::io::Error>().is_some_and(&pred)))
}

/// Object-safe form of [`has`] for lists of ignorable errors (`&[&dyn ErrMatch]`).
pub trait ErrMatch: Send + Sync {
    fn matches(&self, err: &anyhow::Error) -> bool;
}

impl<T: StdError + PartialEq + Send + Sync + 'static> ErrMatch for T {
    fn matches(&self, err: &anyhow::Error) -> bool {
        has(err, self)
    }
}

/// An error that exists only as text: the sentinels of libraries and peers whose type is not known here
/// (`use of closed network connection`). Matches when an element of the chain prints exactly this text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrText<'a>(pub &'a str);

impl ErrMatch for ErrText<'_> {
    fn matches(&self, err: &anyhow::Error) -> bool {
        has_where(err, |cause| cause.to_string() == self.0)
    }
}

/// A list of ignorable errors as the `&[&dyn ErrMatch]` the quorum reducers take.
pub fn as_matchers<T: ErrMatch>(list: &[T]) -> Vec<&dyn ErrMatch> {
    list.iter().map(|error| error as &dyn ErrMatch).collect()
}
