//! Tiny XML DOM used to (de)serialise the S3 wire documents (hand written, on top of the
//! quick-xml tokenizer; namespaces are ignored, elements are matched by local name).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use quick_xml::events::Event;
use quick_xml::reader::Reader;

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    /// First child with the given name.
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// All children with the given name.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// Text of the first child with the given name ("" if absent).
    pub fn text_of(&self, name: &str) -> String {
        self.child(name).map(|c| c.text.clone()).unwrap_or_default()
    }

    pub fn has(&self, name: &str) -> bool {
        self.child(name).is_some()
    }
}

/// Parse a document, returning its root element.
pub fn parse(data: &[u8]) -> Result<Node, String> {
    let mut reader = Reader::from_reader(data);
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Err(e) => return Err(format!("XML syntax error at position {}: {}", reader.buffer_position(), e)),
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => {
                let name = e.local_name().as_ref().to_string();
                stack.push(Node { name, text: String::new(), children: Vec::new() });
            }
            Ok(Event::Empty(e)) => {
                let name = e.local_name().as_ref().to_string();
                let n = Node { name, text: String::new(), children: Vec::new() };
                match stack.last_mut() {
                    Some(p) => p.children.push(n),
                    None => root = Some(n),
                }
            }
            Ok(Event::End(_)) => {
                // the reader checks that end tags match, so the stack is never empty here; popping through a
                // `for` keeps the closing of the root element free of an unreachable "nothing to close" branch
                for n in stack.pop().into_iter() {
                    match stack.last_mut() {
                        Some(p) => p.children.push(n),
                        None => root = Some(n),
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.into_inner());
                }
            }
            Ok(Event::GeneralRef(r)) => {
                if let Some(top) = stack.last_mut() {
                    match crate::vendor::xmlref::ref_text(&r) {
                        Ok(s) => top.text.push_str(&s),
                        Err(e) => return Err(format!("XML text error: {}", e)),
                    }
                }
            }
            Ok(Event::CData(t)) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.into_inner());
                }
            }
            _ => {}
        }
        buf.clear();
    }
    root.ok_or_else(|| "EOF".to_string())
}

/// Escape character data / attribute values.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
    out
}

/// Builder helper: `<name>escaped text</name>`.
pub fn el(name: &str, text: &str) -> String {
    format!("<{0}>{1}</{0}>", name, escape(text))
}

pub const XML_HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
