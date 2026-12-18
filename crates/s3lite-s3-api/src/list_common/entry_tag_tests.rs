use super::*;

#[test]
fn a_listing_with_no_entry_list_has_no_tags_to_add() {
    assert_eq!(with_every_tag(None), None);
}
