//! Minimal XML reading/writing for the flat S3 configuration documents the console exchanges with the server.

/// escape makes text safe inside an XML element.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// tag returns the unescaped text of the first `<name>` element ("" when absent).
pub fn tag(xml: &str, name: &str) -> String {
    blocks(xml, name).first().map(|b| unescape(b)).unwrap_or_default()
}

/// blocks returns the inner XML of every `<name>` element (non-nested use).
pub fn blocks(xml: &str, name: &str) -> Vec<String> {
    let (open, close) = (format!("<{}>", name), format!("</{}>", name));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(s) = rest.find(&open) {
        let after = &rest[s + open.len()..];
        let Some(e) = after.find(&close) else { break };
        out.push(after[..e].to_string());
        rest = &after[e + close.len()..];
    }
    out
}

/// has tells whether the element is present (also in its self-closing form).
pub fn has(xml: &str, name: &str) -> bool {
    xml.contains(&format!("<{}>", name)) || xml.contains(&format!("<{}/>", name))
}

/// element renders `<name>text</name>`.
pub fn element(name: &str, text: &str) -> String {
    format!("<{0}>{1}</{0}>", name, escape(text))
}
