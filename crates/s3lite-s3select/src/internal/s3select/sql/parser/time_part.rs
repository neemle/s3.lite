
// TimePart is a unit of time DATE_ADD, DATE_DIFF and EXTRACT work in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimePart {
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
}
