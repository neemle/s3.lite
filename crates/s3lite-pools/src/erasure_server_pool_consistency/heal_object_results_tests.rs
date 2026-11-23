#[cfg(test)]
use crate::prelude::*;
#[cfg(test)]
use crate::*;
#[cfg(test)]
use crate::admin_types;
#[cfg(test)]
use crate::erasure_server_pool_consistency::error_object::reduce_heal_object_results;

#[cfg(test)]
mod heal_object_results_tests {
    use super::*;

    fn item(bucket: &str, object: &str) -> admin_types::HealResultItem {
        admin_types::HealResultItem { type_: admin_types::HEAL_ITEM_OBJECT, bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }
    }

    #[test]
    fn first_success_wins() {
        let (result, err) = reduce_heal_object_results("b", "o", "", vec![item("b", "o"), item("b", "o2")], vec![None, None]);
        assert!(err.is_none());
        assert_eq!(result.object, "o");
    }

    #[test]
    fn real_error_keeps_the_result_of_its_pool() {
        // the failing pool is the second one: its item (bucket/object) must come back with the error
        let errs: Vec<Option<Error>> = vec![Some(ObjectNotFound { bucket: "b".into(), object: "o".into(), ..Default::default() }.into()), Some(anyhow!("boom"))];
        let (result, err) = reduce_heal_object_results("b", "o", "", vec![admin_types::HealResultItem::default(), item("b", "o")], errs);
        assert_eq!(err.unwrap().to_string(), "boom");
        assert_eq!((result.bucket.as_str(), result.object.as_str()), ("b", "o"));
    }

    #[test]
    fn not_found_everywhere_still_names_the_object() {
        let not_found = || -> Option<Error> { Some(ObjectNotFound { bucket: "b".into(), object: "o".into(), ..Default::default() }.into()) };
        let (result, err) = reduce_heal_object_results("b", "o", "", vec![admin_types::HealResultItem::default(); 2], vec![not_found(), not_found()]);
        assert!(is_err_object_not_found(&err.unwrap()));
        assert_eq!((result.bucket.as_str(), result.object.as_str(), result.type_.clone()), ("b", "o", admin_types::HEAL_ITEM_OBJECT));

        let version_not_found = || -> Option<Error> { Some(VersionNotFound { bucket: "b".into(), object: "o".into(), version_id: "v".into(), ..Default::default() }.into()) };
        let (result, err) = reduce_heal_object_results("b", "o", "v", vec![admin_types::HealResultItem::default(); 2], vec![version_not_found(), version_not_found()]);
        assert!(is_err_version_not_found(&err.unwrap()));
        assert_eq!(result.version_id, "v");
    }
}
