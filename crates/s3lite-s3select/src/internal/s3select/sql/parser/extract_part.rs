use crate::internal::s3select::sql::parser::TimePart;

// ExtractPart is what EXTRACT takes of a timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExtractPart {
    Part(TimePart),
    TimezoneHour,
    TimezoneMinute,
}
