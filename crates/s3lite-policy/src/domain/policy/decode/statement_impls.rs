use crate::domain::policy::wire_json::Dec;
use crate::domain::policy::statement::Statement;
use serde::de::Deserializer;
use crate::domain::policy::decode::DocumentDecoder;
use crate::domain::policy::decode::decode_raw;

impl<'de> serde::Deserialize<'de> for Statement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Statement, D::Error> {
        decode_raw(deserializer, |node, data| {
            let mut errors = Dec::new("Statement", false);
            let state = DocumentDecoder::new(&mut errors, data).statement(node);
            errors.finish(state).map_err(|error| error.text())
        })
    }
}
