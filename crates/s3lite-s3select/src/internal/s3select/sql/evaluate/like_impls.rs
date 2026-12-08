use crate::internal::s3select::sql::errors::err_like_invalid_inputs;
use crate::internal::s3select::sql::parser::Like;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::stringfuncs::{RUNE_ZERO, eval_sql_like};
use crate::internal::s3select::sql::value::{
    Value, from_bool,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::evaluate::err_like::{err_like_invalid_escape, like_text};

impl Like {
pub(super) fn eval_like_node(&self, record: Option<&dyn Record>, arg: &mut Value, table_alias: &str) -> Result<Box<Value>> {
        let text = like_text(arg)?;

        let pattern = like_text(&mut *self.pattern.eval_node(record, table_alias)?)?;

        if let Some(escape) = self.escape_char.as_ref() {
            let escape = like_text(&mut *escape.eval_node(record, table_alias)?)?;
            if escape.chars().count() > 1 {
                let error = err_like_invalid_escape();
                return Err(err_like_invalid_inputs(error).into());
            }
        }

        // the escape character is evaluated and checked, but the reference matches with the zero rune
        // whatever it is
        let match_result = eval_sql_like(&text, &pattern, RUNE_ZERO)?;

        Ok(from_bool(match_result != self.not))
    }
}
