//! PORT OF go-src/internal/s3select/sql/utils.go (134 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::sql::parser::{
    Condition, ConditionOperand, Expression, Identifier, JSONPath, JSONPathElement, MultOp,
    ObjectKey, Operand, PrimaryTerm, TableExpression, UnaryTerm,
};
use crate::internal::s3select::sql::statement::BASE_TABLE_NAME;
use base64::Engine as _;
use std::sync::Arc;
use std::cell::RefCell;

// String functions

impl JSONPath {
    pub(crate) fn new(base_key: Identifier, path_expr: Vec<Arc<JSONPathElement>>) -> JSONPath {
        let mut path_string = base_key.0.clone();
        for element in path_expr.iter() {
            path_string.push_str(&element.string());
        }
        JSONPath { base_key, path_expr, path_string, stripped: RefCell::new((String::new(), Vec::new())) }
    }

    // String - returns the JSONPath representation
    pub fn string(&self) -> &str {
        &self.path_string
    }

    // StripTableAlias removes a table alias from the path. The result is also
    // cached for repeated lookups during SQL query evaluation.
    pub(crate) fn strip_table_alias(&self, table_alias: &str) -> Vec<Arc<JSONPathElement>> {
        let mut stripped = self.stripped.borrow_mut();
        if stripped.0 == table_alias {
            return stripped.1.clone();
        }

        let has_table_alias = self.base_key.0 == table_alias || self.base_key.0.to_lowercase() == BASE_TABLE_NAME;
        let path_expr = if has_table_alias {
            self.path_expr.clone()
        } else {
            let mut elements: Vec<Arc<JSONPathElement>> = Vec::with_capacity(self.path_expr.len() + 1);
            elements.push(Arc::new(JSONPathElement::Key(ObjectKey::Id(self.base_key.clone()))));
            elements.extend(self.path_expr.iter().cloned());
            elements
        };
        *stripped = (table_alias.to_string(), path_expr.clone());
        path_expr
    }

    // isValid - the path is valid when it is only the table name, or starts with the table alias or the table name
    pub(crate) fn refers_to_table(&self, table_alias: &str) -> bool {
        self.path_expr.is_empty() || self.base_key.0 == table_alias || self.base_key.0.to_lowercase() == BASE_TABLE_NAME
    }
}

impl JSONPathElement {
    pub fn string(&self) -> String {
        match self {
            JSONPathElement::Key(key) => key.string(),
            JSONPathElement::Index(index) => format!("[{index}]"),
            JSONPathElement::ObjectWildcard => ".*".to_string(),
            JSONPathElement::ArrayWildcard => "[*]".to_string(),
        }
    }
}

impl ObjectKey {
    pub fn string(&self) -> String {
        match self {
            ObjectKey::Lit(lit) => format!("['{lit}']"),
            ObjectKey::Id(id) => format!(".{}", id.0),
        }
    }

    pub(crate) fn key_string(&self) -> &str {
        match self {
            ObjectKey::Lit(lit) => lit,
            ObjectKey::Id(id) => &id.0,
        }
    }
}

impl Expression {
    // singlePath - the path expression when the expression is nothing but one path (no operators, no comparisons)
    pub(crate) fn single_path(&self) -> Option<&JSONPath> {
        let [and] = self.and.as_slice() else { return None };
        let [Condition::Operand(ConditionOperand { operand, condition_rhs: None })] = and.condition.as_slice() else {
            return None;
        };
        match operand {
            Operand { left: MultOp { left: UnaryTerm { negated: false, term: PrimaryTerm::Path(path) }, right: tail }, right: rest }
                if tail.is_empty() && rest.is_empty() =>
            {
                Some(path)
            }
            _ => None,
        }
    }
}

// getLastKeypathComponent checks if the given expression is a path
// expression, and if so extracts the last dot separated component of
// the path. Otherwise it returns false.
pub(crate) fn get_last_keypath_component(expression: &Expression) -> Option<String> {
    let jpath = expression.single_path()?;
    // Check if path expression ends in a key
    if let Some(last) = jpath.path_expr.last() {
        let JSONPathElement::Key(_) = **last else { return None };
    }
    let path = jpath.string();
    Some(path.rsplit_once('.').map_or(path, |(_, last)| last).to_string())
}

impl TableExpression {
    // HasKeypath returns if the from clause has a key path -
    // e.g. S3object[*].id
    pub(crate) fn has_keypath(&self) -> bool {
        self.table.path_expr.len() > 1
    }
}
