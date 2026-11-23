//! Lifecycle documents: every token kind the decoder sees, the validation of each element and the XML written back.

mod are_validated;
mod invalid_filters;
mod they_rules;
mod constants;

use are_validated::{accepted, parse, refused, rule_with};
use invalid_filters::{invalid_and_filters, invalid_and_filters_with_tags, invalid_top_level_filters, valid_filter_documents};
use constants::{ALL_ELEMENTS_DOCUMENT, EXPIRATIONS_ALLOWED, EXPIRATION_REFUSALS, EXPIRE, MARSHALLED_PARTS};
