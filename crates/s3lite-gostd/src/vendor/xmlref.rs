//! The text a quick-xml general reference event stands for: the reader delivers `&amp;`, `&#34;` and the like as
//! `Event::GeneralRef` between the `Event::Text` pieces, where encoding/xml hands over one unescaped CharData.
use quick_xml::events::BytesRef;

/// `&#34;` / `&#x22;` and the five predefined entities as text; an unknown entity or a bad number is an error text.
pub fn ref_text(r: &BytesRef<'_>) -> Result<String, String> {
    if let Some(c) = r.resolve_char_ref().map_err(|e| e.to_string())? {
        return Ok(c.to_string());
    }
    let name = r.xml10_content();
    quick_xml::escape::unescape(&format!("&{name};")).map(std::borrow::Cow::into_owned).map_err(|e| e.to_string())
}
