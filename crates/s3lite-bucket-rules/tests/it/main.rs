//! Integration tests of s3lite-bucket-rules: public contract only (`s3lite_bucket_rules::{domain, internal}`).
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod common;
mod cors;
mod encryption;
mod event_arn;
mod event_config;
mod event_name;
mod event_rules;
mod lifecycle_eval;
mod lifecycle_xml;
mod object_lock;
mod panics;
mod replication;
mod versioning;
