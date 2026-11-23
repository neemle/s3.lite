
/// What the fake server does after one protocol line.
pub(super) enum Outcome {
    Hangup,
    Nothing,
    Answer(String),
}
