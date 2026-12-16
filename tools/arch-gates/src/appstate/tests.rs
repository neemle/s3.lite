use super::*;
use std::fs;
use std::path::PathBuf;

/// A tree of its own, removed when the test ends.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("arch-gates-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("crates")).unwrap();
        fs::create_dir_all(root.join("arch")).unwrap();
        Self(root)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn row(&self, name: &str) -> Option<Row> {
        count(&self.0).unwrap().into_iter().find(|(found, _)| found == name).map(|(_, row)| row)
    }

    fn check(&self) -> u8 {
        run(&self.0, &["check".to_string()]).unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn state_uses_and_foreign_hub_names_are_counted_per_crate() {
    let tree = Tree::new("hubs");
    let api = "fn f(app: &AppState) { app.iam.iam_sys.x(); let _: IAMSys; let _: NotificationSys; }\n";
    tree.write("crates/s3lite-api/src/a.rs", api);
    tree.write("crates/s3lite-iam/src/b.rs", "fn g(app: &AppState) { let _: IAMSys; let _: NotificationSys; }\n");
    tree.write("crates/s3lite-api/src/a_tests.rs", "fn t(app: &AppState) {}\n");
    tree.write("crates/s3lite-app/src/c.rs", "fn w(app: &AppState) { let _: IAMSys; }\n");
    assert_eq!(tree.row("s3lite-api"), Some([1, 1, 0, 0, 2]));
    // the owner of IAMSys may name it; it may not name the notification system
    assert_eq!(tree.row("s3lite-iam").unwrap()[4], 1);
    // the composition root is exempt from the hub count
    assert_eq!(tree.row("s3lite-app").unwrap()[4], 0);
}

#[test]
fn a_field_that_only_shares_a_slice_name_is_no_slice_use() {
    let tree = Tree::new("slices");
    let file = "crates/s3lite-notify/src/k.rs";
    tree.write(file, "fn close(&self) { self.batch.as_ref().map(|it| it.close()); info.buckets.clone(); x.iam.is_none(); }\n");
    assert_eq!(tree.row("s3lite-notify"), None, "Option and Clone adapters after a slice name are no slice use");
    tree.write(file, "fn f(app: &App) { app.batch.batch_config.read(); }\n");
    assert_eq!(tree.row("s3lite-notify").unwrap()[1], 1, "a real field of a slice is still counted");
    tree.write(file, "fn f() { a.rt.cloned_at; a.rt().x; s.slice::<T>(); h.cells.set(); }\n");
    assert_eq!(tree.row("s3lite-notify"), Some([0, 1, 2, 1, 0]));
}

#[test]
fn imports_strings_and_test_folders_are_no_uses() {
    let tree = Tree::new("skips");
    let imports = "use x::{\n    IAMSys, AppState,\n};\npub(crate) use y::AppState;\nfn f() { \"IAMSys\"; }\n";
    tree.write("crates/s3lite-api/src/a.rs", imports);
    for skipped in ["tests/t.rs", "testkit/t.rs", "flow_tests/t.rs", "tests.rs"] {
        tree.write(&format!("crates/s3lite-api/src/{skipped}"), "fn f(app: &AppState) {}\n");
    }
    assert_eq!(tree.row("s3lite-api"), None);
}

#[test]
fn a_rise_fails_the_check_and_a_fall_does_not() {
    let tree = Tree::new("rise");
    tree.write("crates/s3lite-api/src/a.rs", "fn f(app: &AppState) { let _: IAMSys; }\n");
    let base = r#"{"s3lite-api": {"app_state_type": 1, "slice_field": 0, "slice_accessor": 0, "hub_concrete": 1}}"#;
    tree.write("arch/appstate_baseline.json", base);
    assert_eq!(tree.check(), 0);
    tree.write("crates/s3lite-api/src/a.rs", "fn f(app: &AppState) { let _: IAMSys; let _: IAMSys; }\n");
    assert_eq!(tree.check(), 1);
    tree.write("crates/s3lite-api/src/a.rs", "fn f() {}\n");
    assert_eq!(tree.check(), 0);
}

#[test]
fn a_crate_that_is_not_in_the_baseline_starts_at_zero() {
    let tree = Tree::new("new");
    tree.write("crates/s3lite-new/src/a.rs", "fn f(app: &AppState) {}\n");
    tree.write("arch/appstate_baseline.json", "{}");
    assert_eq!(tree.check(), 1);
}

#[test]
fn a_tree_or_a_baseline_that_cannot_be_read_is_an_error() {
    let tree = Tree::new("bad");
    tree.write("crates/s3lite-api/src/a.rs", "fn f(app: &AppState) {}\n");
    tree.write("arch/appstate_baseline.json", r#"{"s3lite-api": {"app_state_type": "9"}}"#);
    assert!(run(&tree.0, &[]).is_err());
    assert!(run(&tree.0.join("nowhere"), &[]).is_err());
}

#[test]
fn update_refuses_to_raise_and_writes_a_fall() {
    let tree = Tree::new("update");
    tree.write("crates/s3lite-api/src/a.rs", "fn f(app: &AppState, b: AppState) {}\n");
    tree.write("arch/appstate_baseline.json", r#"{"s3lite-api": {"app_state_type": 1}}"#);
    let update = ["update".to_string()];
    assert_eq!(run(&tree.0, &update), Ok(1));
    tree.write("crates/s3lite-api/src/a.rs", "fn f(app: &AppState) {}\n");
    assert_eq!(run(&tree.0, &update), Ok(0));
    assert_eq!(tree.check(), 0);
}
