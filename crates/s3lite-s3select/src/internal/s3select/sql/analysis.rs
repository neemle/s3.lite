//! PORT OF go-src/internal/s3select/sql/analysis.go (343 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::parser::{
    Condition, ConditionOperand, ConditionRHS, Expression, FuncExpr, In, JSONPath, ListExpr,
    MultOp, Operand, PrimaryTerm, Select, SelectExpression, SimpleFunc, SubstringFunc,
};
use crate::internal::s3select::sql::timestampfuncs::{date_add, date_diff, extract};
use base64::Engine as _;
use anyhow::anyhow;
use crate::prelude::Error;

// Query analysis - The query is analyzed to determine if it involves
// aggregation.
//
// Aggregation functions - An expression that involves aggregation of
// rows in some manner. Requires all input rows to be processed,
// before a result is returned.
//
// Row function - An expression that depends on a value in the
// row. They have an output for each input row.
//
// Some types of a queries are not valid. For example, an aggregation
// function combined with a row function is meaningless ("AVG(s.Age) +
// s.Salary"). Analysis determines if such a scenario exists so an
// error can be returned.

// Fatal error for query processing.
pub(crate) fn err_nested_aggregation() -> Error { anyhow!("Cannot nest aggregations") }
pub(crate) fn err_function_not_implemented() -> Error { anyhow!("Function is not yet implemented") }
pub(crate) fn err_invalid_keypath() -> Error { anyhow!("A provided keypath is invalid") }

// qProp contains analysis info about an SQL term.
#[derive(Debug, Default)]
pub(crate) struct QProp {
    pub is_aggregation: bool,
    pub is_row_func: bool,

    pub err: Option<Error>,
}

impl QProp {
    fn err(error: Error) -> QProp {
        QProp { err: Some(error), ..Default::default() }
    }

    fn row_func() -> QProp {
        QProp { is_row_func: true, ..Default::default() }
    }

    // `combine` combines a pair of `qProp`s, so that errors are
    // propagated correctly, and checks that an aggregation is not being
    // combined with a row-function term.
    pub(crate) fn combine(&mut self, other: QProp) {
        if self.err.is_some() {
            // Do nothing
        } else if other.err.is_some() {
            self.err = other.err;
        } else {
            self.is_aggregation = self.is_aggregation || other.is_aggregation;
            self.is_row_func = self.is_row_func || other.is_row_func;
            if self.is_aggregation && self.is_row_func {
                self.err = Some(err_nested_aggregation());
            }
        }
    }

    // the combination of the properties of the parts
    fn of<'a, T: 'a>(parts: impl IntoIterator<Item = &'a T>, analyze: impl Fn(&T) -> QProp) -> QProp {
        let mut result = QProp::default();
        for part in parts {
            result.combine(analyze(part));
        }
        result
    }
}

impl SelectExpression {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        if self.all {
            return QProp::row_func();
        }
        QProp::of(&self.expressions, |ex| ex.expression.analyze(select))
    }
}

impl Expression {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        QProp::of(&self.and, |and| QProp::of(&and.condition, |condition| condition.analyze(select)))
    }
}

impl Condition {
    fn analyze(&self, select: &Select) -> QProp {
        match self {
            Condition::Operand(operand) => operand.analyze(select),
            Condition::Not(condition) => condition.analyze(select),
        }
    }
}

impl ListExpr {
    fn analyze(&self, select: &Select) -> QProp {
        QProp::of(&self.elements, |element| element.analyze(select))
    }
}

impl ConditionOperand {
    fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        result.combine(self.operand.analyze(select));
        if let Some(rhs) = self.condition_rhs.as_ref() {
            result.combine(rhs.analyze(select));
        }
        result
    }
}

impl ConditionRHS {
    fn analyze(&self, select: &Select) -> QProp {
        match self {
            ConditionRHS::Compare(compare) => compare.operand.analyze(select),
            ConditionRHS::Between(between) => {
                let mut result = QProp::default();
                result.combine(between.start.analyze(select));
                result.combine(between.end.analyze(select));
                result
            }
            ConditionRHS::In(in_) => in_.analyze(select),
            ConditionRHS::Like(like) => {
                let mut result = QProp::default();
                result.combine(like.pattern.analyze(select));
                if let Some(escape) = like.escape_char.as_ref() {
                    result.combine(escape.analyze(select));
                }
                result
            }
        }
    }
}

impl JSONPath {
    // the analysis of a path expression: a row function when it is valid
    fn analyze(&self, select: &Select) -> QProp {
        if !self.refers_to_table(&select.from.as_) {
            return QProp::err(err_invalid_keypath());
        }
        QProp::row_func()
    }
}

impl In {
    fn analyze(&self, select: &Select) -> QProp {
        match self {
            In::Path(path) => path.analyze(select),
            In::List(list) => list.analyze(select),
        }
    }
}

impl Operand {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        result.combine(self.left.analyze(select));
        for (_, term) in self.right.iter() {
            result.combine(term.analyze(select));
        }
        result
    }
}

impl MultOp {
    fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        result.combine(self.left.term.analyze(select));
        for (_, term) in self.right.iter() {
            result.combine(term.term.analyze(select));
        }
        result
    }
}

impl PrimaryTerm {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        match self {
            PrimaryTerm::Value(_) => QProp::default(),
            PrimaryTerm::Path(path) => path.analyze(select),
            PrimaryTerm::List(list) => list.analyze(select),
            PrimaryTerm::Func(function) => function.analyze(select),
        }
    }
}

impl FuncExpr {
    fn analyze(&self, select: &Select) -> QProp {
        match self {
            FuncExpr::Cast(cast) => cast.expr.analyze(select),
            FuncExpr::Extract(extract) => extract.from.analyze(select),
            FuncExpr::DateAdd(date_add) => {
                let mut result = QProp::default();
                result.combine(date_add.quantity.analyze(select));
                result.combine(date_add.timestamp.analyze(select));
                result
            }
            FuncExpr::DateDiff(date_diff) => {
                let mut result = QProp::default();
                result.combine(date_diff.timestamp1.analyze(select));
                result.combine(date_diff.timestamp2.analyze(select));
                result
            }
            // Handle aggregation function calls
            FuncExpr::CountStar(_) => QProp { is_aggregation: true, ..Default::default() },
            FuncExpr::Count(argument, _) => analyze_aggregated(argument, select),
            FuncExpr::Aggregate(aggregate) => aggregate.analyze(select),
            FuncExpr::Simple(func, args) => analyze_simple_func(*func, args, select),
            FuncExpr::Trim(trim) => {
                let mut result = QProp::default();
                if let Some(chars) = trim.trim_chars.as_ref() {
                    result.combine(chars.analyze(select));
                }
                result.combine(trim.trim_from.analyze(select));
                result
            }
            FuncExpr::Substring(substring) => analyze_substring(substring, select),
        }
    }
}

fn analyze_simple_func(func: SimpleFunc, args: &[Expression], select: &Select) -> QProp {
    let (name, requirement, count_ok): (&str, &str, fn(usize) -> bool) = match func {
        SimpleFunc::Coalesce => ("COALESCE", "needs at least one argument", |n| n != 0),
        SimpleFunc::NullIf => ("NULLIF", "needs exactly 2 arguments", |n| n == 2),
        SimpleFunc::CharLength => ("CHAR_LENGTH", "needs exactly 2 arguments", |n| n == 1),
        SimpleFunc::CharacterLength => ("CHARACTER_LENGTH", "needs exactly 2 arguments", |n| n == 1),
        SimpleFunc::Lower => ("LOWER", "needs exactly 2 arguments", |n| n == 1),
        SimpleFunc::Upper => ("UPPER", "needs exactly 2 arguments", |n| n == 1),
        SimpleFunc::UtcNow => {
            // UTCNOW takes no arguments
            if !args.is_empty() {
                return QProp::err(anyhow!("UTCNOW() takes no arguments"));
            }
            return QProp::default();
        }
        // TODO: implement other functions
        SimpleFunc::ToString | SimpleFunc::ToTimestamp => return QProp::err(err_function_not_implemented()),
    };
    // all arguments of a function whose argument count must satisfy `countOk`
    if !count_ok(args.len()) {
        return QProp::err(anyhow!("{name} {requirement}"));
    }
    QProp::of(args, |arg| arg.analyze(select))
}

impl Aggregate {
    // analyzeAggregation - an aggregation function call: AVG, MAX, MIN, SUM, COUNT.
    fn analyze(&self, select: &Select) -> QProp {
        if self.args.len() != 1 {
            return QProp::err(anyhow!("{} takes exactly one argument", self.kind.name()));
        }
        analyze_aggregated(&self.args[0], select)
    }
}

// the analysis of an aggregation of an expression: the expression must not aggregate itself
fn analyze_aggregated(argument: &Expression, select: &Select) -> QProp {
    let argument = argument.analyze(select);
    if argument.err.is_some() {
        return argument;
    }
    if argument.is_aggregation {
        return QProp::err(err_nested_aggregation());
    }
    QProp { is_aggregation: true, ..Default::default() }
}

fn analyze_substring(substring: &SubstringFunc, select: &Select) -> QProp {
    let mut result = QProp::default();
    result.combine(substring.expr.analyze(select));
    result.combine(substring.start.analyze(select));
    if substring.from_form {
        // Go analyzes the string again where it should analyze the FOR argument
        if substring.length.is_some() {
            result.combine(substring.expr.analyze(select));
        }
    } else if let Some(length) = substring.length.as_ref() {
        result.combine(length.analyze(select));
    }
    result
}
