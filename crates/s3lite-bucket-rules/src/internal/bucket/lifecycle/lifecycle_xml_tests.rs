use super::*;
use crate::internal::bucket::object::lock::Retention;
use std::collections::HashMap;
use std::io::{self, Read};

mod legacy_lifecycle_xml_actions;
mod lifecycle_filter_and_scalar_fields;
mod lifecycle_validation_diagnostics;

fn document(rules: &str) -> String {
    format!("<LifecycleConfiguration>{rules}</LifecycleConfiguration>")
}

fn enabled_rule(fields: &str) -> String {
    format!("<Rule><Status>Enabled</Status>{fields}</Rule>")
}

fn parse_fields(fields: &str) -> anyhow::Result<Lifecycle> {
    Lifecycle::unmarshal_xml_bytes(document(&enabled_rule(fields)).as_bytes())
}

const DAYS: &str = "<Expiration><Days>14</Days></Expiration>";
const TAG: &str = "<Tag><Key>team</Key><Value>archive</Value></Tag>";
const TRANSITION: &str = "<Transition><Days>2</Days><StorageClass>COLD</StorageClass></Transition>";
