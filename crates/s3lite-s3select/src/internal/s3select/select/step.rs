
/// What the evaluation does after one pass of its main loop.
pub(super) enum Step {
    /// go on with the next record
    Continue,
    /// leave the loop; a pending error is reported to the client
    Break,
    /// the evaluation is complete
    Return,
}
