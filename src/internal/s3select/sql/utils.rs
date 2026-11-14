//! PORT OF go-src/internal/s3select/sql/utils.go (134 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// String functions

impl JSONPath {
    // String - returns the JSONPath representation
    pub fn String(&self) -> String {
        if self.pathString.borrow().len() == 0 {
            let mut parts: Vec<String> = vec![String::new(); self.PathExpr.len() + 1];
            parts[0] = self.BaseKey.as_ref().unwrap().String();
            for (i, pe) in self.PathExpr.iter().enumerate() {
                parts[i + 1] = pe.String();
            }
            *self.pathString.borrow_mut() = parts.join("");
        }
        self.pathString.borrow().clone()
    }

    // StripTableAlias removes a table alias from the path. The result is also
    // cached for repeated lookups during SQL query evaluation.
    pub fn StripTableAlias(&self, tableAlias: &str) -> Vec<Arc<JSONPathElement>> {
        if *self.strippedTableAlias.borrow() == tableAlias {
            return self.strippedPathExpr.borrow().clone();
        }

        let hasTableAlias = self.BaseKey.as_ref().unwrap().String() == tableAlias
            || self.BaseKey.as_ref().unwrap().String().to_lowercase() == baseTableName.to_lowercase();
        let pathExpr: Vec<Arc<JSONPathElement>>;
        if hasTableAlias {
            pathExpr = self.PathExpr.clone();
        } else {
            let mut pe: Vec<Arc<JSONPathElement>> = Vec::with_capacity(self.PathExpr.len() + 1);
            pe.push(Arc::new(JSONPathElement {
                Key: Some(Box::new(ObjectKey { ID: self.BaseKey.clone(), ..Default::default() })),
                ..Default::default()
            }));
            pe.extend(self.PathExpr.iter().cloned());
            pathExpr = pe;
        }
        *self.strippedTableAlias.borrow_mut() = tableAlias.to_string();
        *self.strippedPathExpr.borrow_mut() = pathExpr;
        self.strippedPathExpr.borrow().clone()
    }
}

impl JSONPathElement {
    pub fn String(&self) -> String {
        if self.Key.is_some() {
            return self.Key.as_ref().unwrap().String();
        } else if self.Index.is_some() {
            return format!("[{}]", self.Index.unwrap());
        } else if self.ObjectWildcard {
            return ".*".to_string();
        } else if self.ArrayWildcard {
            return "[*]".to_string();
        }
        String::new()
    }
}

impl Identifier {
    // String removes double quotes in quoted identifiers
    pub fn String(&self) -> String {
        if self.Unquoted.is_some() {
            return self.Unquoted.as_ref().unwrap().clone();
        }
        self.Quoted.as_ref().unwrap().0.clone()
    }
}

impl ObjectKey {
    pub fn String(&self) -> String {
        if self.Lit.is_some() {
            return format!("['{}']", self.Lit.as_ref().unwrap().0);
        }
        format!(".{}", self.ID.as_ref().unwrap().String())
    }

    pub fn keyString(&self) -> String {
        if self.Lit.is_some() {
            return self.Lit.as_ref().unwrap().0.clone();
        }
        self.ID.as_ref().unwrap().String()
    }
}

// getLastKeypathComponent checks if the given expression is a path
// expression, and if so extracts the last dot separated component of
// the path. Otherwise it returns false.
pub fn getLastKeypathComponent(e: &Expression) -> (String, bool) {
    if e.And.len() > 1
        || e.And[0].Condition.len() > 1
        || e.And[0].Condition[0].Not.is_some()
        || e.And[0].Condition[0].Operand.as_ref().unwrap().ConditionRHS.is_some()
    {
        return (String::new(), false);
    }

    let operand = e.And[0].Condition[0].Operand.as_ref().unwrap().Operand.as_ref().unwrap();
    if operand.Right.len() > 0
        || operand.Left.as_ref().unwrap().Right.len() > 0
        || operand.Left.as_ref().unwrap().Left.as_ref().unwrap().Negated.is_some()
        || operand.Left.as_ref().unwrap().Left.as_ref().unwrap().Primary.as_ref().unwrap().JPathExpr.is_none()
    {
        return (String::new(), false);
    }

    // Check if path expression ends in a key
    let jpath = operand.Left.as_ref().unwrap().Left.as_ref().unwrap().Primary.as_ref().unwrap().JPathExpr.as_ref().unwrap();
    let n = jpath.PathExpr.len();
    if n > 0 && jpath.PathExpr[n - 1].Key.is_none() {
        return (String::new(), false);
    }
    let mut ps = jpath.String();
    if let Some(idx) = ps.rfind('.') {
        // Get last part of path string.
        ps = ps[idx + 1..].to_string();
    }
    (ps, true)
}

impl TableExpression {
    // HasKeypath returns if the from clause has a key path -
    // e.g. S3object[*].id
    pub fn HasKeypath(&self) -> bool {
        self.Table.as_ref().unwrap().PathExpr.len() > 1
    }
}
