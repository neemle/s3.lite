use super::*;

// A search of the next level below a base finds the direct children and nothing else.
#[test]
fn a_one_level_search_finds_the_direct_children_only() {
    let dir = Dir::default()
        .with(Entry::new("dc=x", &[]))
        .with(Entry::new("cn=a,dc=x", &[]))
        .with(Entry::new("cn=b,cn=a,dc=x", &[]));
    let names = |scope: i64| dir.in_scope("DC=x", scope).iter().map(|entry| entry.dn.clone()).collect::<Vec<_>>();
    assert_eq!(names(0), vec!["dc=x"]);
    assert_eq!(names(1), vec!["cn=a,dc=x"]);
    assert_eq!(names(2).len(), 3);
}
