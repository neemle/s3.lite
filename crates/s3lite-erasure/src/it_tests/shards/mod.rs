//! The shard pipeline against readers, writers, sources and sinks that fail on cue: which damage a decode reports so that
//! the caller heals, how the read quorum failure counts the offline drives, which readers are tried first, short and
//! inconsistent shards, and the failures of encode and heal.

mod constants;
mod that_are;
mod heal_shards;
mod behaviour;
mod scripted;
mod shelf;
mod failing_sink;
mod memory_shards;
mod failing_source;

