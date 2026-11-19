//! The `parser:"..."` struct tags of go-src/internal/s3select/sql/parser.go, verbatim, as data for the participle
//! v0.7.1 engine (`vendor::participle::engine`), which is what produces Go's accept / reject verdicts and error texts.
use crate::vendor::participle::engine;
use engine::{Conv, FieldDef, StructDef};

macro_rules! f {
    ($name:expr, $tag:expr, $target:expr) => {
        FieldDef { name: $name, tag: $tag, target: $target, conv: Conv::None }
    };
}

macro_rules! fc {
    ($name:expr, $tag:expr, $conv:expr) => {
        FieldDef { name: $name, tag: $tag, target: None, conv: $conv }
    };
}

pub static GRAMMAR: &[StructDef] = &[
    StructDef { name: "ObjectKey", fields: &[
        f!("Lit", r#" "[" @LitString "]""#, None),
        f!("ID", r#"| "." @@"#, Some("Identifier")),
    ] },
    StructDef { name: "Select", fields: &[
        f!("Expression", r#""SELECT" @@"#, Some("SelectExpression")),
        f!("From", r#""FROM" @@"#, Some("TableExpression")),
        f!("Where", r#"( "WHERE" @@ )?"#, Some("Expression")),
        f!("Limit", r#"( "LIMIT" @@ )?"#, Some("LitValue")),
    ] },
    StructDef { name: "SelectExpression", fields: &[
        f!("All", r#"  @"*""#, None),
        f!("Expressions", r#"| @@ { "," @@ }"#, Some("AliasedExpression")),
    ] },
    StructDef { name: "TableExpression", fields: &[
        f!("Table", r#"@@"#, Some("JSONPath")),
        f!("As", r#"( "AS"? @Ident )?"#, None),
    ] },
    StructDef { name: "JSONPathElement", fields: &[
        f!("Key", r#"  @@"#, Some("ObjectKey")),
        fc!("Index", r#"| "[" @Int "]""#, Conv::Int),
        f!("ObjectWildcard", r#"| @".*""#, None),
        f!("ArrayWildcard", r#"| @"[*]""#, None),
    ] },
    StructDef { name: "JSONPath", fields: &[
        f!("BaseKey", r#" @@"#, Some("Identifier")),
        f!("PathExpr", r#"(@@)*"#, Some("JSONPathElement")),
    ] },
    StructDef { name: "AliasedExpression", fields: &[
        f!("Expression", r#"@@"#, Some("Expression")),
        f!("As", r#"[ "AS" @Ident | "AS" @LitString ]"#, None),
    ] },
    StructDef { name: "Expression", fields: &[f!("And", r#"@@ ( "OR" @@ )*"#, Some("AndCondition"))] },
    StructDef { name: "ListExpr", fields: &[
        f!("Elements", r#""(" @@ ( "," @@ )* ")" | "[" @@ ( "," @@ )* "]""#, Some("Expression")),
    ] },
    StructDef { name: "AndCondition", fields: &[f!("Condition", r#"@@ ( "AND" @@ )*"#, Some("Condition"))] },
    StructDef { name: "Condition", fields: &[
        f!("Operand", r#"  @@"#, Some("ConditionOperand")),
        f!("Not", r#"| "NOT" @@"#, Some("Condition")),
    ] },
    StructDef { name: "ConditionOperand", fields: &[
        f!("Operand", r#"@@"#, Some("Operand")),
        f!("ConditionRHS", r#"@@?"#, Some("ConditionRHS")),
    ] },
    StructDef { name: "ConditionRHS", fields: &[
        f!("Compare", r#"  @@"#, Some("Compare")),
        f!("Between", r#"| @@"#, Some("Between")),
        f!("In", r#"| "IN" @@"#, Some("In")),
        f!("Like", r#"| @@"#, Some("Like")),
    ] },
    StructDef { name: "Compare", fields: &[
        f!("Operator", r#"@( "<>" | "<=" | ">=" | "=" | "<" | ">" | "!=" | "IS" "NOT" | "IS")"#, None),
        f!("Operand", r#"  @@"#, Some("Operand")),
    ] },
    StructDef { name: "Like", fields: &[
        f!("Not", r#" @"NOT"? "#, None),
        f!("Pattern", r#" "LIKE" @@ "#, Some("Operand")),
        f!("EscapeChar", r#" ("ESCAPE" @@)? "#, Some("Operand")),
    ] },
    StructDef { name: "Between", fields: &[
        f!("Not", r#" @"NOT"? "#, None),
        f!("Start", r#" "BETWEEN" @@ "#, Some("Operand")),
        f!("End", r#" "AND" @@ "#, Some("Operand")),
    ] },
    StructDef { name: "In", fields: &[
        f!("JPathExpr", r#"@@"#, Some("JSONPath")),
        f!("ListExpr", r#"| @@"#, Some("ListExpr")),
    ] },
    StructDef { name: "Operand", fields: &[
        f!("Left", r#"@@"#, Some("MultOp")),
        f!("Right", r#"(@@)*"#, Some("OpFactor")),
    ] },
    StructDef { name: "OpFactor", fields: &[
        f!("Op", r#"@("+" | "-")"#, None),
        f!("Right", r#"@@"#, Some("MultOp")),
    ] },
    StructDef { name: "MultOp", fields: &[
        f!("Left", r#"@@"#, Some("UnaryTerm")),
        f!("Right", r#"(@@)*"#, Some("OpUnaryTerm")),
    ] },
    StructDef { name: "OpUnaryTerm", fields: &[
        f!("Op", r#"@("*" | "/" | "%")"#, None),
        f!("Right", r#"@@"#, Some("UnaryTerm")),
    ] },
    StructDef { name: "UnaryTerm", fields: &[
        f!("Negated", r#"  @@"#, Some("NegatedTerm")),
        f!("Primary", r#"| @@"#, Some("PrimaryTerm")),
    ] },
    StructDef { name: "NegatedTerm", fields: &[f!("Term", r#""-" @@"#, Some("PrimaryTerm"))] },
    StructDef { name: "PrimaryTerm", fields: &[
        f!("Value", r#"  @@"#, Some("LitValue")),
        f!("JPathExpr", r#"| @@"#, Some("JSONPath")),
        f!("ListExpr", r#"| @@"#, Some("ListExpr")),
        f!("SubExpression", r#"| "(" @@ ")""#, Some("Expression")),
        f!("FuncCall", r#"| @@"#, Some("FuncExpr")),
    ] },
    StructDef { name: "FuncExpr", fields: &[
        f!("SFunc", r#"  @@"#, Some("SimpleArgFunc")),
        f!("Count", r#"| @@"#, Some("CountFunc")),
        f!("Cast", r#"| @@"#, Some("CastFunc")),
        f!("Substring", r#"| @@"#, Some("SubstringFunc")),
        f!("Extract", r#"| @@"#, Some("ExtractFunc")),
        f!("Trim", r#"| @@"#, Some("TrimFunc")),
        f!("DateAdd", r#"| @@"#, Some("DateAddFunc")),
        f!("DateDiff", r#"| @@"#, Some("DateDiffFunc")),
    ] },
    StructDef { name: "SimpleArgFunc", fields: &[
        f!("FunctionName", r#" @("AVG" | "MAX" | "MIN" | "SUM" |  "COALESCE" | "NULLIF" | "TO_STRING" | "TO_TIMESTAMP" | "UTCNOW" | "CHAR_LENGTH" | "CHARACTER_LENGTH" | "LOWER" | "UPPER") "#, None),
        f!("ArgsList", r#""(" (@@ ("," @@)*)?")""#, Some("Expression")),
    ] },
    StructDef { name: "CountFunc", fields: &[
        f!("StarArg", r#" "COUNT" "(" ( @"*"?"#, None),
        f!("ExprArg", r#" @@? )! ")""#, Some("Expression")),
    ] },
    StructDef { name: "CastFunc", fields: &[
        f!("Expr", r#" "CAST" "(" @@ "#, Some("Expression")),
        f!("CastType", r#" "AS" @("BOOL" | "INT" | "INTEGER" | "STRING" | "FLOAT" | "DECIMAL" | "NUMERIC" | "TIMESTAMP") ")" "#, None),
    ] },
    StructDef { name: "SubstringFunc", fields: &[
        f!("Expr", r#" "SUBSTRING" "(" @@ "#, Some("PrimaryTerm")),
        f!("From", r#" ( "FROM" @@ "#, Some("Operand")),
        f!("For", r#"   ("FOR" @@)? ")" "#, Some("Operand")),
        f!("Arg2", r#" | "," @@ "#, Some("Operand")),
        f!("Arg3", r#"   ("," @@)? ")" )"#, Some("Operand")),
    ] },
    StructDef { name: "ExtractFunc", fields: &[
        f!("Timeword", r#" "EXTRACT" "(" @( "YEAR":Timeword | "MONTH":Timeword | "DAY":Timeword | "HOUR":Timeword | "MINUTE":Timeword | "SECOND":Timeword | "TIMEZONE_HOUR":Timeword | "TIMEZONE_MINUTE":Timeword ) "#, None),
        f!("From", r#" "FROM" @@ ")" "#, Some("PrimaryTerm")),
    ] },
    StructDef { name: "TrimFunc", fields: &[
        f!("TrimWhere", r#" "TRIM" "(" ( @( "LEADING" | "TRAILING" | "BOTH" ) "#, None),
        f!("TrimChars", r#"             @@?  "#, Some("PrimaryTerm")),
        f!("TrimFrom", r#"             "FROM" )? @@ ")" "#, Some("PrimaryTerm")),
    ] },
    StructDef { name: "DateAddFunc", fields: &[
        f!("DatePart", r#" "DATE_ADD" "(" @( "YEAR":Timeword | "MONTH":Timeword | "DAY":Timeword | "HOUR":Timeword | "MINUTE":Timeword | "SECOND":Timeword ) ",""#, None),
        f!("Quantity", r#" @@ ",""#, Some("Operand")),
        f!("Timestamp", r#" @@ ")""#, Some("PrimaryTerm")),
    ] },
    StructDef { name: "DateDiffFunc", fields: &[
        f!("DatePart", r#" "DATE_DIFF" "(" @( "YEAR":Timeword | "MONTH":Timeword | "DAY":Timeword | "HOUR":Timeword | "MINUTE":Timeword | "SECOND":Timeword ) "," "#, None),
        f!("Timestamp1", r#" @@ "," "#, Some("PrimaryTerm")),
        f!("Timestamp2", r#" @@ ")" "#, Some("PrimaryTerm")),
    ] },
    StructDef { name: "LitValue", fields: &[
        fc!("Float", r#"(  @Float"#, Conv::Float),
        fc!("Int", r#" | @Int"#, Conv::Float),
        f!("String", r#" | @LitString"#, None),
        f!("Boolean", r#" | @("TRUE" | "FALSE")"#, None),
        f!("Null", r#" | @"NULL""#, None),
        f!("Missing", r#" | @"MISSING")"#, None),
    ] },
    StructDef { name: "Identifier", fields: &[
        f!("Unquoted", r#"  @Ident"#, None),
        f!("Quoted", r#"| @QuotIdent"#, None),
    ] },
];
