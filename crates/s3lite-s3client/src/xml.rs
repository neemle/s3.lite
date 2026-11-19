//! Tiny XML DOM used to (de)serialise the S3 wire documents (hand written, on top of the
//! quick-xml tokenizer; namespaces are ignored, elements are matched by local name).
#![warn(unused_must_use)]
use quick_xml::events::Event;
use quick_xml::reader::Reader;

#[derive(Debug, Clone, Default)]
pub(crate) struct Node {
    pub name: String,
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    /// First child with the given name.
    pub(crate) fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    /// All children with the given name.
    pub(crate) fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// Text of the first child with the given name ("" if absent).
    pub(crate) fn text_of(&self, name: &str) -> String {
        self.child(name).map(|child| child.text.clone()).unwrap_or_default()
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.child(name).is_some()
    }
}

/// Parse a document, returning its root element.
pub(crate) fn parse(data: &[u8]) -> Result<Node, String> {
    let mut reader = Reader::from_reader(data);
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let mut buffer = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Err(error) => return Err(format!("XML syntax error at position {}: {}", reader.buffer_position(), error)),
            Ok(Event::Eof) => break,
            Ok(ev) => handle_event(ev, &mut stack, &mut root)?,
        }
        buffer.clear();
    }
    root.ok_or_else(|| "EOF".to_string())
}

/// Applies one tokenizer event to the open-element stack (and the finished root).
fn handle_event(ev: Event<'_>, stack: &mut Vec<Node>, root: &mut Option<Node>) -> Result<(), String> {
    match ev {
        Event::Start(start) => stack.push(element_of(&start)),
        Event::Empty(empty) => attach(stack, root, element_of(&empty)),
        Event::End(_) => {
            // the reader checks that end tags match, so the stack is never empty here; popping through a
            // `for` keeps the closing of the root element free of an unreachable "nothing to close" branch
            for n in stack.pop().into_iter() {
                attach(stack, root, n);
            }
        }
        Event::Text(text) => append_text(stack, &text.into_inner()),
        Event::CData(text) => append_text(stack, &text.into_inner()),
        Event::GeneralRef(reference) => {
            if let Some(top) = stack.last_mut() {
                let text = s3lite_xmlio::ref_text(&reference).map_err(|error| format!("XML text error: {error}"))?;
                top.text.push_str(&text);
            }
        }
        _ => {}
    }
    Ok(())
}

fn element_of(start: &quick_xml::events::BytesStart<'_>) -> Node {
    Node { name: start.local_name().as_ref().to_string(), text: String::new(), children: Vec::new() }
}

/// Adds a finished element to its parent; without a parent it is the document root.
fn attach(stack: &mut [Node], root: &mut Option<Node>, n: Node) {
    match stack.last_mut() {
        Some(parent) => parent.children.push(n),
        None => *root = Some(n),
    }
}

fn append_text(stack: &mut [Node], text: &str) {
    if let Some(top) = stack.last_mut() {
        top.text.push_str(text);
    }
}

/// Escape character data / attribute values.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&#34;"),
            '\'' => out.push_str("&#39;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            character => out.push(character),
        }
    }
    out
}

/// Builder helper: `<name>escaped text</name>`.
pub(crate) fn el(name: &str, text: &str) -> String {
    format!("<{0}>{1}</{0}>", name, escape(text))
}

pub(crate) const XML_HEADER: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
