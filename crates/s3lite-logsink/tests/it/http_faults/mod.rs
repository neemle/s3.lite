//! The http sink against a scripted transport: answers a real endpoint rarely gives (a refusal, a hang, an auth failure),
//! retries and their limit, helper workers, the queue directory and the hand-over of queued entries to a replacement.

mod answer;
mod scripted;
mod target_that;
mod global_when;

use answer::{Answer};
use scripted::{Scripted};
use target_that::{config, recording, stop};
