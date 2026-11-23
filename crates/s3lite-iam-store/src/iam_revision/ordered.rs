
// Whether the write goes on to storage after the record was ordered against the stored revision.
pub(super) enum Ordered {
    Proceed,
    Finished,
}
