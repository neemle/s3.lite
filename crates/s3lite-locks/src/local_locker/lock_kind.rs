
/// Which kind of lock an unlock names.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LockKind {
    Write,
    Read,
}
