use crate::internal::s3select::sql::timestamp_text::part::Part;

/// A layout of the SQL timestamp text form: its reference layout text and its elements.
pub(super) struct Layout {
    pub(super) text: &'static str,
    pub(super) parts: &'static [Part],
}
