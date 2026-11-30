use super::*;

fn page(prefix: &str, delimiter: &str, encoding: &str, max_keys: i32) -> View {
    View { prefix: prefix.to_string(), delimiter: delimiter.to_string(), encoding: encoding.to_string(), max_keys }
}

#[test]
fn a_bare_listing_request_gets_the_default_page() {
    let bare = View::of(None, None, None, None);
    assert_eq!((bare.prefix.as_str(), bare.delimiter.as_str(), bare.encoding.as_str()), ("", "", ""));
    assert_eq!(bare.max_keys, MAX_OBJECT_LIST as i32, "an unpaged listing answers a whole page limit");
}

#[test]
fn the_prefix_delimiter_encoding_and_limit_of_the_request_are_kept() {
    let asked = View::of(Some(&"a/b/".to_string()), Some(&"/".to_string()), Some(&EncodingType::from("url".to_string())), Some(7));
    assert_eq!((asked.prefix.as_str(), asked.delimiter.as_str(), asked.encoding.as_str()), ("a/b/", "/", "url"));
    assert_eq!(asked.max_keys, 7);
}

#[test]
fn a_negative_limit_is_answered_as_the_max_keys_error() {
    assert_eq!(page("", "", "", -1).check("").unwrap_err().code(), from_code(ERR_INVALID_MAX_KEYS).code());
}

#[test]
fn only_url_encoding_is_accepted_and_the_method_is_matched_without_case() {
    assert_eq!(page("", "", "base64", 10).check("").unwrap_err().code(), from_code(ERR_INVALID_ENCODING_METHOD).code());
    assert!(page("", "", "URL", 10).check("").is_ok(), "the client may write the method in any case");
    assert!(page("", "", "", 10).check("").is_ok(), "no encoding at all is the plain listing");
}

#[test]
fn a_prefix_the_object_layer_cannot_hold_is_rejected() {
    assert_eq!(page("a//b", "", "", 10).check("").unwrap_err().code(), from_code(ERR_INVALID_OBJECT_NAME).code(), "an empty path component is no prefix");
    assert!(page("a/b/", "", "", 10).check("").is_ok());
}

#[test]
fn a_marker_outside_the_prefix_is_not_implemented() {
    assert_eq!(page("a/", "", "", 10).check("b/1").unwrap_err().code(), from_code(ERR_NOT_IMPLEMENTED).code(), "the listing cannot skip back out of the prefix");
    assert!(page("a/", "", "", 10).check("a/x").is_ok());
    assert!(page("", "", "", 10).check("").is_ok(), "an empty marker pages from the first key");
}

#[test]
fn names_are_encoded_only_for_a_url_listing_and_the_s3_exceptions_survive() {
    assert_eq!(page("", "", "", 10).enc("a b/c*d~e"), "a b/c*d~e", "a plain listing shows the key as stored");
    assert_eq!(page("", "", "url", 10).enc("a b/c*d~e"), "a+b/c*d%7Ee", "the slash and the star stay, the tilde is forced");
}

#[test]
fn an_encoded_name_that_is_empty_is_no_field_at_all() {
    let url = page("", "", "url", 10);
    assert_eq!(url.encoded(""), None);
    assert_eq!(url.encoded("a b"), Some("a+b".to_string()));
    assert_eq!(url.encoding_type().map(|kind| kind.as_str().to_string()), Some("url".to_string()));
    assert_eq!(page("", "", "", 10).encoding_type().map(|kind| kind.as_str().to_string()), None);
}

#[test]
fn every_common_prefix_is_encoded_and_an_empty_page_stays_an_empty_list() {
    let url = page("", "", "url", 10);
    let prefixes = url.common_prefixes(&["a b/".to_string(), "c/".to_string()]).expect("a listing always answers the list");
    assert_eq!(prefixes.iter().map(|group| group.prefix.as_deref().unwrap_or_default()).collect::<Vec<_>>(), vec!["a+b/", "c/"]);
    assert_eq!(url.common_prefixes(&[]).expect("an empty page is still a list").len(), 0);
}

#[test]
fn every_listed_object_carries_the_owner_of_the_deployment() {
    let shown = owner();
    assert_eq!(shown.display_name.as_deref(), Some("s3lite"), "the display name of the listing is fixed");
    assert_eq!(shown.id.as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
}

#[test]
fn the_nameless_placeholders_of_the_object_layer_are_not_listed() {
    let objects = [
        ObjectInfo { name: "a".to_string(), ..Default::default() },
        ObjectInfo { name: String::new(), ..Default::default() },
        ObjectInfo { name: "b".to_string(), ..Default::default() },
    ];
    assert_eq!(named(&objects).map(|object| object.name.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
}

use crate::ctx::Cx;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use s3s::dto::ETag;

/// A context of a request: the storage class of a listing reads the life cycle state and the KMS of the request.
fn context() -> Cx {
    let (request, _) = request("ListObjects", ("bucket", ""), http::Method::GET, "/bucket", headers(&[]), (), ScriptedObjects::default());
    Cx::of(&request)
}

#[test]
fn an_object_that_carries_no_storage_class_is_shown_under_the_default_of_the_deployment() {
    let context = context();
    assert_eq!(storage_class(&context, &ObjectInfo { storage_class: String::new(), ..Default::default() }), GLOBAL_SRV_DEFAULT_STORAGE_CLASS);
}

#[test]
fn the_storage_class_an_object_carries_is_shown_as_it_was_stored() {
    let context = context();
    let stored = ObjectInfo { storage_class: "REDUCED_REDUNDANCY".to_string(), ..Default::default() };
    assert_eq!(storage_class(&context, &stored), "REDUCED_REDUNDANCY", "a client that is not the Veeam case keeps its class");
}

#[test]
fn an_entry_of_a_listing_is_the_encoded_key_with_the_etag_the_size_and_the_owner() {
    let context = context();
    let view = View { prefix: String::new(), delimiter: String::new(), encoding: "url".to_string(), max_keys: 10 };
    let object = ObjectInfo {
        name: "a b/1".to_string(),
        e_tag: "5b3c2a8".to_string(),
        size: 7,
        storage_class: "STANDARD".to_string(),
        mod_time: s3lite_time::Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
        ..Default::default()
    };
    let shown = object_of(&context, &view, &object, Some(owner()));
    assert_eq!(shown.key.as_deref(), Some("a+b/1"));
    assert_eq!(shown.e_tag.as_ref().and_then(|tag| tag.as_strong()), Some("5b3c2a8"));
    assert_eq!(shown.size, Some(7));
    assert_eq!(shown.storage_class.as_ref().map(|class| class.as_str()), Some("STANDARD"));
    assert_eq!(shown.owner.as_ref().and_then(|who| who.id.clone()).as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID));
}

#[test]
fn an_object_with_no_etag_has_no_etag_field_and_no_owner_when_the_listing_does_not_ask_one() {
    let context = context();
    let view = View { prefix: String::new(), delimiter: String::new(), encoding: String::new(), max_keys: 10 };
    let shown = object_of(&context, &view, &ObjectInfo { name: "a".to_string(), ..Default::default() }, None);
    assert_eq!(shown.e_tag, None, "an empty etag is no field at all");
    assert_eq!(shown.owner, None);
    assert_eq!(shown.key.as_deref(), Some("a"));
}

#[test]
fn the_etags_of_a_plain_page_are_shown_exactly_as_the_layer_stored_them() {
    let context = context();
    let mut objects = vec![
        ObjectInfo { name: "a".to_string(), e_tag: "5b3c2a8".to_string(), ..Default::default() },
        ObjectInfo { name: "b".to_string(), e_tag: "\"9f2-1\"".to_string(), ..Default::default() },
    ];
    s3lite_rt::block_on(reveal_etags(&context, &mut objects)).expect("a page of unencrypted objects needs no key");
    assert_eq!(objects.iter().map(|object| object.e_tag.as_str()).collect::<Vec<_>>(), vec!["5b3c2a8", "\"9f2-1\""]);
    assert_eq!(etag(&objects[1].e_tag), Some(ETag::Strong("9f2-1".to_string())), "the quotes of a stored etag are not part of its value");
}