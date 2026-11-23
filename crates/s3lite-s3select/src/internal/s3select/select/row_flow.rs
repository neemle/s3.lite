
/// What the evaluation does after one input row.
pub(super) enum RowFlow {
    /// go on with the next row
    Next,
    /// skip the rest of the rows of this input record
    SkipRows,
    /// leave the main loop
    StopAll,
    /// the evaluation is complete
    Return,
}
