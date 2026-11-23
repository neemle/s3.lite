use anyhow::anyhow;
use crate::prelude::Result;
use crate::vendor::participle::engine;
use std::sync::Arc as StdArc;

/// A lexed token.
#[derive(Debug, Clone, Default)]
pub struct Token {
    pub type_: String,
    pub value: String,
    pub line: usize,
    pub column: usize,
}

impl Token {
    pub(crate) fn eof(&self) -> bool {
        self.type_ == "EOF"
    }
}

/// lexer.Definition: compiled regexp lexer.
#[derive(Debug, Clone)]
pub(crate) struct Definition {
    re: StdArc<regex::Regex>,
    // capture group index -> name ("" if unnamed)
    names: StdArc<Vec<String>>,
}

impl Definition {
    /// Symbols returns the symbol names defined by the lexer.
    pub(crate) fn symbols(&self) -> Vec<String> {
        self.names.iter().filter(|n| !n.is_empty()).cloned().collect()
    }

    /// Lex the whole input into tokens (a trailing EOF token is appended).
    pub(crate) fn lex(&self, input: &str) -> Result<Vec<Token>> {
        let mut out: Vec<Token> = Vec::new();
        let mut pos = Position { offset: 0, line: 1, col: 1 };
        while pos.offset < input.len() {
            let rest = &input[pos.offset..];
            let (ttype, mlen) = self.match_token(rest, &pos)?;
            let text = &rest[..mlen];
            out.extend(ttype.map(|token_type| Token { type_: token_type, value: text.to_string(), line: pos.line, column: pos.col }));
            pos.advance(text);
        }
        out.push(Token { type_: "EOF".to_string(), value: String::new(), line: pos.line, column: pos.col });
        Ok(out)
    }

    /// matchToken matches one token at the start of `rest`: its type (None when it is discarded) and length.
    fn match_token(&self, rest: &str, pos: &Position) -> Result<(Option<String>, usize)> {
        let invalid = || {
            let ch = rest.chars().next().unwrap_or(' ');
            anyhow!("{}:{}: invalid token {}", pos.line, pos.col, engine::quote_rune(ch))
        };
        let Some(caps) = self.re.captures(rest) else { return Err(invalid()) };
        // first matched group decides the token type (every alternative of the pattern is a group of its own, which is
        // not empty; the whole match, group 0, has no name)
        let (i, mlen) = (1..caps.len()).find_map(|i| caps.get(i).map(|matched| (i, matched.end()))).unwrap_or((0, caps[0].len()));
        Ok(((!self.names[i].is_empty()).then(|| self.names[i].clone()), mlen))
    }
}

/// Position is the offset, line and column the lexer has reached.
struct Position {
    offset: usize,
    line: usize,
    col: usize,
}

impl Position {
    fn advance(&mut self, text: &str) {
        if text.contains('\n') {
            self.line += text.matches('\n').count();
            self.col = 1 + text.chars().rev().take_while(|character| *character != '\n').count();
        } else {
            self.col += text.chars().count();
        }
        self.offset += text.len();
    }
}

impl Definition {
    /// lexer.Regexp creates a lexer definition from a regular expression, which is a constant of the program.
    /// Each named sub-expression in the regular expression matches a token. Anonymous sub-expressions
    /// will be matched and discarded.
    pub(crate) fn new(pattern: &str) -> Definition {
        let re = regex::Regex::new(&format!("^(?:{pattern})")).expect("the lexer pattern is a regular expression");
        let names: Vec<String> = re.capture_names().map(|name| name.unwrap_or("").to_string()).collect();
        Definition { re: StdArc::new(re), names: StdArc::new(names) }
    }
}
