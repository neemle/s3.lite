use s3lite_types::cmd::StorageError as SE;

/// What a scripted shard reader does when it is asked.
#[derive(Clone, Copy)]
pub(super) enum Behaviour {
    Serve,
    ServeAtMost(usize),
    Fail(SE),
}
