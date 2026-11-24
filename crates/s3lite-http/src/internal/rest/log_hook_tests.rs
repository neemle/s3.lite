//! The placeholders of a log message of the REST client: each `%s` takes the next argument, a placeholder without one stays as written.
use super::fill_placeholders;

#[test]
fn each_placeholder_takes_the_next_argument_and_a_placeholder_without_one_stays() {
    assert_eq!(fill_placeholders("no placeholder", &[]), "no placeholder");
    assert_eq!(fill_placeholders("%s and %s", &[&"first", &2]), "first and 2");
    assert_eq!(fill_placeholders("%s and %s and %s", &[&"first"]), "first and %s and %s");
}
