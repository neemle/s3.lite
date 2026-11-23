use crate::domain::policy::condition;
use crate::domain::policy::actionset::ActionSet;
use crate::domain::policy::bucket_policy::{BPStatement, BucketPolicy};
use crate::domain::policy::gojson::{Dec, JsonErr, K, Node, field_index, go_quote, sprint_node, unmarshal_node};
use crate::domain::policy::policy::Policy;
use crate::domain::policy::principal::{Principal, new_principal};
use crate::domain::policy::resource::{Resource, ResourceSet, parse_resource};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{Action, Effect, ID, intern};
use serde::Deserialize;
use crate::domain::kernel::set;
use serde::de::Deserializer;
use crate::domain::policy::decode::document_decoder::DocumentDecoder;
use crate::domain::policy::decode::node_policy::decode_raw;

impl<'de> serde::Deserialize<'de> for Statement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Statement, D::Error> {
        decode_raw(deserializer, |node, data| {
            let mut errors = Dec::new("Statement", false);
            let state = DocumentDecoder::new(&mut errors, data).statement(node);
            errors.finish(state).map_err(|error| error.text())
        })
    }
}
