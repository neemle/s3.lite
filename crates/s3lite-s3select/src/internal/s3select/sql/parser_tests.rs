//! The SQL parser against the REAL Go `sql.ParseSelectStatement` (participle v0.7.1 grammar plus analysis, 2791 valid,
//! malformed and mutated queries run by `scripts/gen_go_sqlparse.sh`, tests/fixtures/go_sqlparse/gen/main.go ->
//! cases.json): the same verdict, the same S3 error code and the same error message for every one of them; and malformed
//! queries never panic.
use super::*;
use crate::internal::s3select::as_select_error;
use s3lite_testkit::catch_panic;

const FIXTURE: &str = include_str!("../../../../tests/fixtures/go_sqlparse/cases.json");

/// (ok, S3 error code, error message)
fn verdict(query: &str) -> (bool, String, String) {
    match parse_select_statement(query) {
        Ok(_) => (true, String::new(), String::new()),
        Err(error) => match as_select_error(&error) {
            Some((code, message, _)) => (false, code, message),
            None => (false, "?".to_string(), error.to_string()),
        },
    }
}

#[test]
fn parse_select_statement_matches_go() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    assert!(cases.len() > 2000);
    let mut bad = Vec::new();
    for case in &cases {
        let query = case["q"].as_str().unwrap();
        let want_ok = case["ok"].as_bool().unwrap();
        let want_code = case["code"].as_str().unwrap_or("");
        let want_message = case["msg"].as_str().unwrap_or("");
        let (ok, code, message) = verdict(query);
        if ok != want_ok || code != want_code || message != want_message {
            bad.push(format!("{query:?}\n   go   : ok={want_ok} {want_code} {want_message}\n   rust : ok={ok} {code} {message}"));
        }
    }
    let shown: Vec<_> = bad.iter().take(25).cloned().collect();
    assert!(bad.is_empty(), "{} of {} queries differ from Go:\n{}", bad.len(), cases.len(), shown.join("\n"));
}

/// xorshift64: a deterministic stream for the mutation test.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn mutate(source: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut mutated = source.to_vec();
    for _ in 0..1 + rng.next() % 4 {
        let at = (rng.next() as usize) % mutated.len().max(1);
        match rng.next() % 4 {
            0 if !mutated.is_empty() => mutated[at] = rng.next() as u8,
            1 if !mutated.is_empty() => {
                mutated.remove(at);
            }
            2 => mutated.insert(at.min(mutated.len()), rng.next() as u8),
            _ => mutated.truncate(at),
        }
    }
    mutated
}

const BAD_SQL: &[&str] = &[
    "", " ", ";", "select", "select *", "select * from", "select * from s3object where", "select ( from s3object",
    "select * from s3object where a = 'unterminated", "select * from s3object where a = \"unterminated",
    "select * from s3object limit -1", "select * from s3object limit 99999999999999999999999",
    "select cast(a as) from s3object", "select a from s3object s join s3object t", "select a b c d from s3object",
    "select * from s3object where a in ()", "select * from s3object where a between 1", "select \u{0} from s3object",
    "select \u{feff}* from s3object", "select * from s3object where a like 'x' escape ''",
    "select substring(a from 0 for -1) from s3object",
    "select * from s3object where a = 1e999999999", "select * from s3object where a = 99999999999999999999999999999999",
    "select date_add(year, 99999999999, a) from s3object", "select to_timestamp('x') from s3object",
    "select utcnow() - from s3object", "select * from s3object[*].a[*][*]", "select s._1._2._3 from s3object s",
];

#[test]
fn the_sql_parser_rejects_garbage_without_panicking() {
    for query in BAD_SQL {
        let outcome = catch_panic(|| parse_select_statement(query).is_ok());
        assert!(outcome.is_ok(), "{query:?} panicked: {:?}", outcome.err());
    }
}

fn parse_error(query: &str) -> Option<(String, String)> {
    let error = parse_select_statement(query).err()?;
    let (code, message, _) = as_select_error(&error)?;
    Some((code, message))
}

#[test]
fn nesting_at_the_limit_parses_and_beyond_it_is_a_clean_error() {
    let ok = format!("select * from s3object where {}1=1{}", "(".repeat(30), ")".repeat(30));
    assert_eq!(parse_error(&ok), None);
    for depth in [33usize, 100, 5000] {
        let query = format!("select * from s3object where {}1=1{}", "(".repeat(depth), ")".repeat(depth));
        let (code, message) = parse_error(&query).unwrap_or_else(|| panic!("depth {depth} must be rejected"));
        assert_eq!(code, "ParseSelectFailure");
        assert!(message.contains("nested too deeply"), "{message}");
        let call = format!("select {}1{} from s3object", "coalesce(".repeat(depth), ")".repeat(depth));
        assert!(parse_error(&call).is_some(), "function nesting {depth}");
    }
}

#[test]
fn long_not_chains_are_bounded_too() {
    let query = |count: usize| format!("select * from s3object where {}a = 1", "not ".repeat(count));
    assert_eq!(parse_error(&query(150)), None);
    let (_, message) = parse_error(&query(250)).expect("250 NOTs are rejected");
    assert!(message.contains("nested too deeply"), "{message}");
}

#[test]
fn mutated_sql_never_panics() {
    let seed = "select s.a, count(*) from s3object s where s.b like 'x%' and cast(s.c as int) between 1 and 9 limit 5";
    let mut rng = Rng(0x9e3779b97f4a7c15);
    for round in 0..400 {
        let query = String::from_utf8_lossy(&mutate(seed.as_bytes(), &mut rng)).to_string();
        assert!(catch_panic(|| parse_select_statement(&query).is_ok()).is_ok(), "mutation {round}: {query:?}");
    }
}

/// What replaces a word of a statement: the words every place of the grammar either takes or refuses with a list of what it
/// expected.
const REPLACEMENTS: &[&str] = &[
    ")", "(", ",", "*", "select", "from", "where", "and", "or", "not", "'x", "1", "1.5", "[", "]", ".", "as", "in", "between", "like", "is", "cast(", "-", "s3object", "year", "leading", "\"q\"", "x",
];

#[test]
fn a_statement_cut_or_changed_at_every_word_is_refused_or_accepted_and_never_panics() {
    let cases: Vec<serde_json::Value> = serde_json::from_str(FIXTURE).unwrap();
    let (mut accepted, mut refused) = (0, 0);
    for case in cases.iter().filter(|case| case["ok"].as_bool().unwrap()) {
        let words: Vec<&str> = case["q"].as_str().unwrap().split(' ').collect();
        let mut variants = Vec::new();
        for at in 0..=words.len() {
            variants.push(words[..at].join(" "));
            for replacement in REPLACEMENTS.iter().take_while(|_| at < words.len()) {
                let mut changed = words.clone();
                changed[at] = replacement;
                variants.push(changed.join(" "));
            }
        }
        for query in variants {
            match catch_panic(|| parse_select_statement(&query).is_ok()) {
                Ok(true) => accepted += 1,
                Ok(false) => refused += 1,
                Err(message) => panic!("{query:?} panicked: {message}"),
            }
        }
    }
    assert!(accepted > 1000 && refused > 10_000, "{accepted} accepted, {refused} refused");
}
