
// SimpleFunc names the functions with simple expression arguments (the aggregations are `Aggregate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SimpleFunc {
    Coalesce,
    NullIf,
    ToString,
    ToTimestamp,
    UtcNow,
    CharLength,
    CharacterLength,
    Lower,
    Upper,
}
