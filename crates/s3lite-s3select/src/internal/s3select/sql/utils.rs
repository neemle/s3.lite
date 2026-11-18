//! PORT OF go-src/internal/s3select/sql/utils.go (134 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// String functions

impl JSONPath {
    // String - returns the JSONPath representation
    pub fn string(&self) -> String {
        if self.path_string.borrow().is_empty() {
            let mut parts: Vec<String> = vec![String::new(); self.path_expr.len() + 1];
            parts[0] = self.base_key.as_ref().unwrap().string();
            for (i, pe) in self.path_expr.iter().enumerate() {
                parts[i + 1] = pe.string();
            }
            *self.path_string.borrow_mut() = parts.join("");
        }
        self.path_string.borrow().clone()
    }

    // StripTableAlias removes a table alias from the path. The result is also
    // cached for repeated lookups during SQL query evaluation.
    pub(crate) fn strip_table_alias(&self, table_alias: &str) -> Vec<Arc<JSONPathElement>> {
        if *self.stripped_table_alias.borrow() == table_alias {
            return self.stripped_path_expr.borrow().clone();
        }

        let has_table_alias = self.base_key.as_ref().unwrap().string() == table_alias
            || self.base_key.as_ref().unwrap().string().to_lowercase() == BASE_TABLE_NAME.to_lowercase();
        let path_expr: Vec<Arc<JSONPathElement>>;
        if has_table_alias {
            path_expr = self.path_expr.clone();
        } else {
            let mut pe: Vec<Arc<JSONPathElement>> = Vec::with_capacity(self.path_expr.len() + 1);
            pe.push(Arc::new(JSONPathElement {
                key: Some(Box::new(ObjectKey { id: self.base_key.clone(), ..Default::default() })),
                ..Default::default()
            }));
            pe.extend(self.path_expr.iter().cloned());
            path_expr = pe;
        }
        *self.stripped_table_alias.borrow_mut() = table_alias.to_string();
        *self.stripped_path_expr.borrow_mut() = path_expr;
        self.stripped_path_expr.borrow().clone()
    }
}

impl JSONPathElement {
    pub fn string(&self) -> String {
        if self.key.is_some() {
            return self.key.as_ref().unwrap().string();
        } else if self.index.is_some() {
            return format!("[{}]", self.index.unwrap());
        } else if self.object_wildcard {
            return ".*".to_string();
        } else if self.array_wildcard {
            return "[*]".to_string();
        }
        String::new()
    }
}

impl Identifier {
    // String removes double quotes in quoted identifiers
    pub fn string(&self) -> String {
        if self.unquoted.is_some() {
            return self.unquoted.as_ref().unwrap().clone();
        }
        self.quoted.as_ref().unwrap().0.clone()
    }
}

impl ObjectKey {
    pub fn string(&self) -> String {
        if self.lit.is_some() {
            return format!("['{}']", self.lit.as_ref().unwrap().0);
        }
        format!(".{}", self.id.as_ref().unwrap().string())
    }

    pub(crate) fn key_string(&self) -> String {
        if self.lit.is_some() {
            return self.lit.as_ref().unwrap().0.clone();
        }
        self.id.as_ref().unwrap().string()
    }
}

// getLastKeypathComponent checks if the given expression is a path
// expression, and if so extracts the last dot separated component of
// the path. Otherwise it returns false.
pub(crate) fn get_last_keypath_component(expression: &Expression) -> (String, bool) {
    if expression.and.len() > 1
        || expression.and[0].condition.len() > 1
        || expression.and[0].condition[0].not.is_some()
        || expression.and[0].condition[0].operand.as_ref().unwrap().condition_rhs.is_some()
    {
        return (String::new(), false);
    }

    let operand = expression.and[0].condition[0].operand.as_ref().unwrap().operand.as_ref().unwrap();
    if !operand.right.is_empty()
        || !operand.left.as_ref().unwrap().right.is_empty()
        || operand.left.as_ref().unwrap().left.as_ref().unwrap().negated.is_some()
        || operand.left.as_ref().unwrap().left.as_ref().unwrap().primary.as_ref().unwrap().j_path_expr.is_none()
    {
        return (String::new(), false);
    }

    // Check if path expression ends in a key
    let jpath = operand.left.as_ref().unwrap().left.as_ref().unwrap().primary.as_ref().unwrap().j_path_expr.as_ref().unwrap();
    let n = jpath.path_expr.len();
    if n > 0 && jpath.path_expr[n - 1].key.is_none() {
        return (String::new(), false);
    }
    let mut ps = jpath.string();
    if let Some(index) = ps.rfind('.') {
        // Get last part of path string.
        ps = ps[index + 1..].to_string();
    }
    (ps, true)
}

impl TableExpression {
    // HasKeypath returns if the from clause has a key path -
    // e.g. S3object[*].id
    pub(crate) fn has_keypath(&self) -> bool {
        self.table.as_ref().unwrap().path_expr.len() > 1
    }
}
