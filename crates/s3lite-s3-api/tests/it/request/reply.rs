use super::*;

pub(crate) struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Reply {
    /// The status and the body, for the message of a failed assertion.
    pub(crate) fn shown(&self) -> String {
        format!("{} {}", self.status, self.text())
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub(crate) fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or("")
    }

    /// The text of the first `<tag>..</tag>` element of the document.
    pub(crate) fn element(&self, tag: &str) -> Option<String> {
        let text = self.text();
        let open = format!("<{tag}");
        let at = text.match_indices(&open).map(|(at, _)| at).find(|at| matches!(text.as_bytes().get(at + open.len()), Some(b'>' | b' ')))?;
        let start = text[at..].find('>')? + at + 1;
        let end = text[start..].find(&format!("</{tag}>"))? + start;
        Some(text[start..end].to_string())
    }

    pub(crate) fn error_code(&self) -> String {
        self.element("Code").unwrap_or_default()
    }
}
