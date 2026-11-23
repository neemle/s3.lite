//! PORT OF go-src/internal/event/config.go (326 lines)

#![warn(unused_must_use)]

mod filter_rule;
mod filter_rule_list;
mod s3_key;
mod common;
mod s3_duplicate;
mod queue;
mod queue_xml;
mod lambda;
mod topic;
mod config;

pub(crate) use filter_rule::FilterRule;
pub(crate) use filter_rule_list::FilterRuleList;
pub use s3_key::S3Key;
pub use common::Common;
pub use s3_duplicate::parse_config;
pub use queue::Queue;
pub use lambda::Lambda;
pub use topic::Topic;
pub use config::Config;

use s3_duplicate::{check_duplicate_queues};
use queue_xml::{QueueXML};
