use std::time::Duration;

/// What the scripted transport does with one request.
pub(super) enum Answer {
    Status(u16),
    Fail(&'static str),
    Slow(Duration),
    Hang,
}
