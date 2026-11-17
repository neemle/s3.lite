//! The part of the slice that the delete lane serves: DeleteObject, DeleteObjects, the object tagging, retention, legal
//! hold and ACL operations. They read every replication, force-delete and bypass header themselves, so unlike the other
//! operations they are claimed whatever headers they carry; and like the old router they ignore query parameters they do
//! not know.
use http::Method;
use std::collections::HashSet;

/// The sub-resources of an object that these operations own, with the methods each one serves.
const OBJECT_SUBRESOURCES: [(&str, &[Method]); 4] = [
    ("tagging", &[Method::GET, Method::PUT, Method::DELETE]),
    ("retention", &[Method::GET, Method::PUT]),
    ("legal-hold", &[Method::GET, Method::PUT]),
    ("acl", &[Method::GET, Method::PUT]),
];

/// The sub-resources of other operations: a request that names one of them is not ours.
const FOREIGN: [&str; 7] = ["uploadId", "uploads", "select", "restore", "attributes", "lambdaArn", "torrent"];

/// Where the request goes: `Some(true)` is answered by s3s, `None` is not decided here.
pub(crate) fn claims(m: &Method, on_object: bool, keys: &HashSet<String>) -> Option<bool> {
    if !on_object {
        return (*m == Method::POST && keys.len() == 1 && keys.contains("delete")).then_some(true);
    }
    if keys.iter().any(|k| FOREIGN.contains(&k.as_str())) {
        return None;
    }
    match OBJECT_SUBRESOURCES.iter().find(|(name, _)| keys.contains(*name)) {
        Some((_, methods)) => methods.contains(m).then_some(true),
        None => (*m == Method::DELETE).then_some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_delete_of_an_object_is_ours_whatever_the_unknown_parameters() {
        assert_eq!(claims(&Method::DELETE, true, &keys(&[])), Some(true));
        assert_eq!(claims(&Method::DELETE, true, &keys(&["versionId", "foo"])), Some(true));
    }

    #[test]
    fn the_other_operations_on_the_same_path_are_not_ours() {
        assert_eq!(claims(&Method::DELETE, true, &keys(&["uploadId"])), None);
        assert_eq!(claims(&Method::DELETE, true, &keys(&["torrent"])), None);
        assert_eq!(claims(&Method::DELETE, true, &keys(&["acl"])), None);
        assert_eq!(claims(&Method::POST, true, &keys(&["uploads"])), None);
    }

    #[test]
    fn the_sub_resources_are_served_for_their_methods() {
        for (name, method) in [("tagging", Method::PUT), ("tagging", Method::GET), ("retention", Method::GET), ("legal-hold", Method::PUT), ("acl", Method::GET)] {
            assert_eq!(claims(&method, true, &keys(&[name, "versionId"])), Some(true), "{name} {method}");
        }
        assert_eq!(claims(&Method::DELETE, true, &keys(&["retention"])), None);
    }

    #[test]
    fn delete_objects_is_a_post_with_delete_on_a_bucket() {
        assert_eq!(claims(&Method::POST, false, &keys(&["delete"])), Some(true));
        assert_eq!(claims(&Method::POST, false, &keys(&[])), None);
        assert_eq!(claims(&Method::DELETE, false, &keys(&["delete"])), None);
    }
}
