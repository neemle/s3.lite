//! Replication rules: element validation, defaults of the optional elements, rule selection and the small value types.

mod constants;
mod are_validated;
mod are_their;

use constants::{ARN, OTHER_ARN};
use are_validated::{ids, opts, parse, rule_xml, valid_rule};
