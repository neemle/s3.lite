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