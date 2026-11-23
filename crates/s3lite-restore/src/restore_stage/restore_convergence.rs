
// restoreConvergence is the outcome of one convergence pass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RestoreConvergence {
    // restoreIncomplete: the drives are not settled yet; try again.
    RestoreIncomplete = 0,
    // restoreConverged: every drive that holds the version holds it
    // unrestored again.
    RestoreConverged,
    // restoreCommitted: the copy reached a write quorum after all, such as
    // when a drive applied a publication whose answer was lost.
    RestoreCommitted,
    // restoreStopped: some drive holds an entry that neither this attempt
    // nor the version before it wrote: someone else changed the version.
    RestoreStopped,
}
