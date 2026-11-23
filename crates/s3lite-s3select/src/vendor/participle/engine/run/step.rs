use crate::vendor::participle::engine::run::p_err::PErr;

// the outcome of one iteration of a repeated group
pub(super) enum Step {
    Next,
    Stop,
    Fail(PErr),
}
