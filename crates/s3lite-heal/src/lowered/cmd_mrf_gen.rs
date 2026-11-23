//! Items lowered out of `cmd/mrf_gen` so that the crates form a DAG (services split, phase A).



use s3lite_msgp as msgp;
use crate::cmd::PartialOperation;
use anyhow::Result;
