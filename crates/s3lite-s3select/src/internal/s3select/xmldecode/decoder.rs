//! `encoding/xml.Decoder`: token stack, name space translation and the end element checks (xml.go Token / popElement).
use std::collections::HashMap;

/// An XML name with its name space (xml.Name).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    pub space: String,
    pub local: String,
}

/// An attribute of a start element (xml.Attr).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attr {
    pub name: Name,
    pub value: String,
}

/// xml.StartElement
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartElement {
    pub name: Name,
    pub attr: Vec<Attr>,
}

/// xml.EndElement
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EndElement {
    pub name: Name,
}

/// xml.Token: CharData, Comment, ProcInst and Directive carry the raw bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    StartElement(StartElement),
    EndElement(EndElement),
    CharData(Vec<u8>),
    Comment(Vec<u8>),
    ProcInst(String, Vec<u8>),
    Directive(Vec<u8>),
}

/// The errors the decoder reports: io.EOF, *xml.SyntaxError and plain errors (`fmt.Errorf`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XmlErr {
    Eof,
    Syntax { msg: String, line: i64 },
    Other(String),
}

impl std::fmt::Display for XmlErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            XmlErr::Eof => f.write_str("EOF"),
            XmlErr::Syntax { msg, line } => write!(f, "XML syntax error on line {line}: {msg}"),
            XmlErr::Other(message) => f.write_str(message),
        }
    }
}

// XmlErr turns into the error values the rest of the port knows: io.EOF, *xml.SyntaxError (which toAPIError maps to
// MalformedXML) and plain errors. (No std::error::Error impl: anyhow would take the blanket `From` for it.)
impl From<XmlErr> for anyhow::Error {
    fn from(xml_err: XmlErr) -> anyhow::Error {
        match xml_err {
            // io.EOF: errors.Is(err, io.EOF) compares the text
            XmlErr::Eof => anyhow::anyhow!("EOF"),
            XmlErr::Syntax { msg, line } => anyhow::Error::new(s3lite_xmlio::SyntaxError { msg, line }),
            XmlErr::Other(message) => anyhow::anyhow!("{message}"),
        }
    }
}

impl XmlErr {
    pub fn is_eof(&self) -> bool {
        matches!(self, XmlErr::Eof)
    }
}

pub(super) enum Frame {
    Start(Name),
    // an undo record: the name space `local` had `url` (when `ok`) before the element that follows on the stack
    Ns { local: String, url: String, ok: bool },
    Eof,
}

/// xml.Decoder over an in-memory document (Strict = true).
pub struct Decoder<'a> {
    pub(super) data: &'a [u8],
    pub(super) pos: usize,
    pub(super) buf: Vec<u8>,
    pub(super) stk: Vec<Frame>,
    pub(super) depth: usize,
    pub(super) need_close: bool,
    pub(super) to_close: Name,
    pub(super) ns: HashMap<String, String>,
    pub(super) err: Option<XmlErr>,
    pub(super) line: i64,
}

const XML_URL: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "xmlns";
const XML: &str = "xml";

impl<'a> Decoder<'a> {
    /// NewDecoder
    pub fn new(data: &'a [u8]) -> Decoder<'a> {
        Decoder {
            data,
            pos: 0,
            buf: Vec::new(),
            stk: Vec::new(),
            depth: 0,
            need_close: false,
            to_close: Name::default(),
            ns: HashMap::new(),
            err: None,
            line: 1,
        }
    }

    /// Depth of the open element stack (xml.Decoder.stkDepth).
    pub(crate) fn stack_depth(&self) -> usize {
        self.depth
    }

    pub(super) fn syntax_error(&self, message: &str) -> XmlErr {
        XmlErr::Syntax { msg: message.to_string(), line: self.line }
    }

    fn eof_on_top(&self) -> bool {
        matches!(self.stk.last(), Some(Frame::Eof))
    }

    /// Token returns the next XML token in the input stream; `Err(Eof)` at the end.
    pub fn token(&mut self) -> Result<Token, XmlErr> {
        if self.eof_on_top() {
            return Err(XmlErr::Eof);
        }
        let token = match self.raw_token() {
            Ok(token) => token,
            Err(XmlErr::Eof) if !self.stk.is_empty() => return Err(self.syntax_error("unexpected EOF")),
            Err(error) => return Err(error),
        };
        match token {
            Token::StartElement(se) => Ok(Token::StartElement(self.start_element(se))),
            Token::EndElement(ee) => self.end_element(ee),
            other => Ok(other),
        }
    }

    // the name space declarations of the attributes apply to the element name and the other attribute names
    fn start_element(&mut self, mut t1: StartElement) -> StartElement {
        for attribute in &t1.attr {
            if attribute.name.space == XMLNS {
                self.set_ns(&attribute.name.local, &attribute.value);
            }
            if attribute.name.space.is_empty() && attribute.name.local == XMLNS {
                self.set_ns("", &attribute.value);
            }
        }
        self.stk.push(Frame::Start(t1.name.clone()));
        self.depth += 1;
        self.translate(&mut t1.name, true);
        for i in 0..t1.attr.len() {
            let mut n = std::mem::take(&mut t1.attr[i].name);
            self.translate(&mut n, false);
            t1.attr[i].name = n;
        }
        t1
    }

    fn set_ns(&mut self, local: &str, value: &str) {
        let old = self.ns.get(local).cloned();
        let ok = old.is_some();
        self.stk.push(Frame::Ns { local: local.to_string(), url: old.unwrap_or_default(), ok });
        self.ns.insert(local.to_string(), value.to_string());
    }

    fn end_element(&mut self, mut t1: EndElement) -> Result<Token, XmlErr> {
        if !self.pop_element(&mut t1) {
            return Err(self.err.clone().unwrap_or(XmlErr::Eof));
        }
        Ok(Token::EndElement(t1))
    }

    /// Apply name space translation to name n. The default name space applies only to element names.
    fn translate(&self, n: &mut Name, is_element_name: bool) {
        if n.space == XMLNS || (n.space.is_empty() && !is_element_name) {
            return;
        }
        if n.space == XML {
            n.space = XML_URL.to_string();
        } else if n.space.is_empty() && n.local == XMLNS {
            return;
        }
        if let Some(namespace) = self.ns.get(&n.space) {
            n.space = namespace.clone();
        }
    }

    // Record that we are ending an element: it must match the element on top of the stack; afterwards the name space
    // translations from before that element are restored.
    fn pop_element(&mut self, end: &mut EndElement) -> bool {
        let top = self.stk.pop();
        let open = match top {
            Some(Frame::Start(n)) => n,
            other => {
                if let Some(f) = other {
                    self.stk.push(f);
                }
                self.err = Some(self.syntax_error(&format!("unexpected end element </{}>", end.name.local)));
                return false;
            }
        };
        self.depth -= 1;
        if let Some(mismatch) = self.mismatch(&open, &end.name) {
            self.err = Some(mismatch);
            return false;
        }
        self.translate(&mut end.name, true);
        self.undo_ns();
        true
    }

    fn mismatch(&self, open: &Name, close: &Name) -> Option<XmlErr> {
        if open.local != close.local {
            return Some(self.syntax_error(&format!("element <{}> closed by </{}>", open.local, close.local)));
        }
        if open.space != close.space {
            let ns = if close.space.is_empty() { "\"\"" } else { close.space.as_str() };
            let message = format!("element <{}> in space {} closed by </{}> in space {}", open.local, open.space, close.local, ns);
            return Some(self.syntax_error(&message));
        }
        None
    }

    fn undo_ns(&mut self) {
        while let Some(Frame::Ns { .. }) = self.stk.last() {
            let Some(Frame::Ns { local, url, ok }) = self.stk.pop() else { break };
            if ok {
                self.ns.insert(local, url);
            } else {
                self.ns.remove(&local);
            }
        }
    }

    /// pushEOF records that `Token` returns io.EOF after the current element (already pushed) is finished.
    pub(crate) fn push_eof(&mut self) {
        let mut i = self.stk.iter().rposition(|f| matches!(f, Frame::Start(_))).unwrap_or(0);
        while i > 0 && matches!(self.stk[i - 1], Frame::Ns { .. }) {
            i -= 1;
        }
        self.stk.insert(i, Frame::Eof);
    }

    /// popEOF undoes a PushEOF: the element must have been finished, so the EOF is on top of the stack.
    pub(crate) fn pop_eof(&mut self) -> bool {
        if self.eof_on_top() {
            self.stk.pop();
            return true;
        }
        false
    }

    /// Skip reads tokens until it has consumed the end element matching the most recent start element already consumed.
    pub fn skip(&mut self) -> Result<(), XmlErr> {
        let mut depth: i64 = 0;
        loop {
            match self.token()? {
                Token::StartElement(_) => depth += 1,
                Token::EndElement(_) if depth == 0 => return Ok(()),
                Token::EndElement(_) => depth -= 1,
                _ => {}
            }
        }
    }
}
