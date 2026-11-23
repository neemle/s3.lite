//! The v3 collectors over canned caches: what they report for the values a cache holds and what they leave out when a
//! cache cannot be loaded or has nothing yet. The values of a running node are the business of the scrape tests.

mod reported_when;
mod without_erasure;

