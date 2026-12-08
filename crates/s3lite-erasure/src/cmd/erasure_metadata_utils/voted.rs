
// Returns number of errors that occurred the most (incl. nil) and the corresponding error value. NB When
// there is more than one error value that occurs maximum number of times, the error value returned depends on
// how the reference's map orders keys. This doesn't affect correctness as long as quorum value is greater
// than or equal to simple majority, since none of the equally maximal values would occur quorum or more
// number of times. The error a vote stands for: nothing (nil), a context cancellation, or the error in that
// slot of the input.
#[derive(Clone, Copy)]
pub(super) enum Voted {
    Nil,
    Canceled,
    Slot(usize),
}
