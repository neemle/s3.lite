//! Heal sequences of the admin API: the state that tracks them, their launch, refusal, stop and status, the results they
//! hand to the client and the traversal that heals buckets and objects through the background heal routine.

mod constants;
mod sequence_are;
mod sequence_stopped;
mod sequence_path;

