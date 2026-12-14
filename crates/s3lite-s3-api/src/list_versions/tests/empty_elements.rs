//! The elements the original writes also when they are empty.
use super::*;

#[test]
fn a_version_with_no_entity_tag_carries_an_empty_element_and_an_ended_listing_an_empty_marker() {
    let mut script = scripted();
    script.versions.objects.retain(|object| !object.delete_marker);
    script.versions.next_version_id_marker = String::new();

    let (document, _) = wire_document(script);

    let versions = entries(&document, "Version");
    assert_eq!(versions.len(), 2, "{document}");
    assert!(versions[1].contains("<ETag></ETag>"), "{document}");
    assert!(document.contains("<NextVersionIdMarker></NextVersionIdMarker>"), "{document}");
}

#[test]
fn a_version_with_no_entity_tag_next_to_a_delete_marker_carries_an_empty_element() {
    let (document, _) = wire_document(scripted());

    let versions = entries(&document, "Version");
    assert_eq!(versions.len(), 2, "{document}");
    assert!(versions[1].contains("<ETag></ETag>"), "{document}");
}
