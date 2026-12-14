use super::objnames::is_single_path_segment;

#[test]
fn a_single_path_segment_is_one_name() {
    for name in ["a", "...", "..a", " ", "part.1", "0f0c3a1ex17"] {
        assert!(is_single_path_segment(name), "{name:?}");
    }
    for name in ["", ".", "..", "a/b", "/", "a\\b", "a\0b"] {
        assert!(!is_single_path_segment(name), "{name:?}");
    }
}
