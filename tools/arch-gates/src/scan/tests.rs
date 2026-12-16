use super::*;

#[test]
fn comments_and_literals_are_blanked() {
    let source = "let a = \"static X: u8 = 1;\"; // static Y: u8 = 2;\n/* static Z: u8 = 3; */ let c = 'x'; let r = r#\"a\"b\"#;\n";
    let out = blank(source);
    assert_eq!(out.len(), source.len());
    assert!(!out.contains("static"), "{out}");
    assert_eq!(out.matches('\n').count(), 2);
}

#[test]
fn multibyte_text_keeps_the_offsets_and_line_breaks() {
    let source = "/* éé /* вкладений */ */\r\nlet s = \"ü\\\"ü\"; let c = 'ß'; let e = '\\u{1F600}'; x";
    let out = blank(source);
    assert_eq!(out.len(), source.len());
    assert!(out.is_ascii(), "{out}");
    assert!(out.ends_with("; x"), "{out}");
    assert_eq!(out.find("\r\n"), source.find("\r\n"));
}

#[test]
fn lifetimes_survive() {
    assert!(blank("fn f<'a>(x: &'a str) {}").contains("'a"));
}

fn statics(source: &str) -> Vec<Static> {
    module_statics(source, &blank(source))
}

#[test]
fn a_multiline_item_with_closure_and_generics() {
    let source = "pub static globalA: Lazy<PLRwLock<Vec<(u8, u8)>>> = Lazy::new(|| {\n    PLRwLock::new(Vec::new())\n});\n\
                  static B: AtomicBool = AtomicBool::new(false);\n    static local: u8 = 1;\n";
    let got = statics(source);
    assert_eq!(got.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["globalA", "B"]);
    let item = &source[got[0].start..got[0].end];
    assert!(item.contains("= Lazy::new(|| {") && item.ends_with("});"), "{item}");
    assert_eq!(got[1].ty, "AtomicBool");
}

#[test]
fn a_fn_pointer_arrow_is_not_an_angle() {
    assert_eq!(statics("static H: Option<fn() -> u8> = None;\n")[0].ty, "Option<fn() -> u8>");
}

#[test]
fn a_unit_tests_folder_is_test_code() {
    assert!(is_test_path("crates/k/src/flow_tests/flow_sites.rs"));
    assert!(is_test_path("crates\\k\\src\\flow_tests\\deeper\\sites.rs"));
}

#[test]
fn a_production_path_that_only_mentions_tests_is_source() {
    assert!(!is_test_path("crates/k/src/speedtest/run.rs"));
    assert!(!is_test_path("crates/k/src/flow_tests.d/run.rs"));
    assert!(!is_test_path("crates/k/src/latests.rs"));
}

#[test]
fn code_behind_the_first_cfg_test_is_cut() {
    assert_eq!(non_test_code("a\nb\n  #[cfg(test)]\nmod t;\n"), "a\nb");
    assert_eq!(non_test_code("#[cfg(test)]\nmod t;\n"), "");
    assert_eq!(non_test_code("a\n"), "a\n");
}
