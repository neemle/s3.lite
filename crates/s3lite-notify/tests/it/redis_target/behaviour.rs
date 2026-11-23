
/// How the fake server answers.
#[derive(Default)]
pub(super) struct Behaviour {
    /// The answer to `TYPE <key>` (`none` when empty).
    pub(super) key_type: String,
    /// Answers `-NOAUTH` to everything but AUTH until this password was given.
    pub(super) password: Option<String>,
    /// Answers `-ERR boom` to `HSET`, `HDEL` and `RPUSH`.
    pub(super) refuse_writes: bool,
    /// Answers `-ERR busy` to `PING`.
    pub(super) refuse_ping: bool,
}
