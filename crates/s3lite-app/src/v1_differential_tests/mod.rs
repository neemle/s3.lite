//! Differential tests of DOS-320: the code the server runs and the `s3lite-v1-*` crates over the same inputs. A case
//! named as a difference pins behaviour that keeps the crate from being wired in; it goes with the old code.

mod approved_behaviour;
mod layout_names;
mod layout_paths;
mod metadata_records;
mod shard_coding;
mod shard_damage;
mod shard_placement;
mod shard_reads;
mod shard_support;
