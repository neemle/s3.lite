
// TrimWhere is the side of the text TRIM cuts. The reference compares the spelling of the keyword as written in
// the statement with the upper case names, so LEADING, TRAILING and BOTH work and any other spelling of them is an
// error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrimWhere {
    Leading,
    Trailing,
    Both,
    Misspelled,
}
