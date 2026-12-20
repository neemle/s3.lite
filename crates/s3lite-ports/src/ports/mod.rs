//! Port traits of the hexagonal architecture, one module per port family (see the crate documentation for the table of
//! traits, their implementers and the planned interface split).
#![warn(unused_must_use)]

pub mod object;
pub mod storage;
pub mod locking;
pub mod iam;
pub mod kms;
pub mod events;
pub mod logging;
pub mod tier;
pub mod context;
pub mod dns;
pub mod cluster;
pub mod metadata;
pub mod shards;
pub mod layout;
pub mod heal;
pub mod drive;
pub mod oldest;
pub mod transform;
