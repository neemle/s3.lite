//! participle v0.7.1 grammar engine used as a *recognizer* (DOS-83, S3 Select parity).
//!
//! Ports nodes.go / context.go / grammar.go / struct.go / stringer.go / parser.go of github.com/alecthomas/participle
//! v0.7.1: the grammar is compiled from the very struct tags of Go's `parser:"..."` fields into the same node graph
//! (strct, group, disjunction, sequence, capture, reference, literal), and parsed with the same lookahead, branching
//! and deepest-error bookkeeping. It does not build values: it decides accept / reject and produces the exact error
//! text Go's `Parser.ParseString` returns (`1:75: unexpected token "x" (expected ...)`). The typed AST of the port is
//! still produced by the hand written parser in `part_02_impl_ctx.rs` / `part_03_impl_ctx.rs`, which only runs on
//! input the recognizer accepted.
mod build;
mod quoting;
mod run;
mod stringer;
mod tags;

pub use build::{Conv, FieldDef, Grammar, StructDef};
pub use quoting::{parse_int_base0, quote_rune};
pub use run::parse;

#[cfg(test)]
mod tests;
