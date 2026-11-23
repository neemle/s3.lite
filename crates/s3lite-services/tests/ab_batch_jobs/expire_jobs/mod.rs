//! Running batch expire jobs over a real object layer: what they remove, what they leave, how they end.

mod rule_job;
mod job_its;

use rule_job::{exists, expire_of, job_of, rule, run, run_as_root};
