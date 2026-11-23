
/// What a failed copy of one object means for the job.
pub(super) enum Verdict {
    /// The job is refused or its dependencies are down: the attempt ends.
    Stop,
    /// The object is not counted: it is already copied, gone, or the attempt is over.
    Ignore,
    /// A locked destination version is left as it is: the job completes with it skipped.
    Skip,
    Fail,
}
