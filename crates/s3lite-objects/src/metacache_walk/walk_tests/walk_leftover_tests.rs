//! A crash between the removal of the xl.meta of an object and the removal of its data leaves data directories that no
//! metadata names. No key makes such a tree, so a listing must not show one as a prefix.
use super::*;

const DATA_DIR: &str = "6b0e7f0a-6b8e-4a52-9c2b-2d8d3a1f4e10";

/// The data of an object at `key` whose xl.meta is gone.
fn leave_data(directory: &LocalDirectory, key: &str) {
    let data_dir = directory.0.join(BUCKET).join(key).join(DATA_DIR);
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(data_dir.join("part.1"), b"data!").unwrap();
}

async fn names(drive: &XlStorage, base_dir: &str, recursive: bool) -> Vec<String> {
    let options = WalkDirOptions { bucket: BUCKET.to_string(), base_dir: base_dir.to_string(), recursive, ..Default::default() };
    listing(drive, options).await.into_iter().map(|entry| entry.name).collect()
}

#[tokio::test]
async fn the_data_left_of_a_deleted_object_is_not_listed_as_a_prefix() {
    let (directory, drive) = LocalDirectory::drive();
    directory.write_object("kept");
    leave_data(&directory, "obj");
    leave_data(&directory, "deep/er/obj");

    assert_eq!(names(&drive, "", false).await, ["kept"]);
    assert_eq!(names(&drive, "", true).await, ["kept"]);
}

#[tokio::test]
async fn a_listing_inside_the_name_of_a_deleted_object_shows_nothing_of_its_data() {
    let (directory, drive) = LocalDirectory::drive();
    leave_data(&directory, "obj");

    assert_eq!(names(&drive, "obj/", false).await, Vec::<String>::new());
}

#[tokio::test]
async fn a_prefix_that_holds_objects_is_listed_beside_left_over_data() {
    let (directory, drive) = LocalDirectory::drive();
    let uuid_key = format!("users/{DATA_DIR}");
    directory.write_object(&uuid_key);
    directory.write_object("parts/part.1");
    leave_data(&directory, "mixed");
    directory.write_object("mixed/child");

    assert_eq!(names(&drive, "", false).await, ["mixed/", "parts/", "users/"]);
    assert_eq!(names(&drive, "mixed/", false).await, ["mixed/child"]);
}

#[tokio::test]
async fn an_empty_directory_left_of_a_deleted_object_is_not_listed_as_a_prefix() {
    let (directory, drive) = LocalDirectory::drive();
    std::fs::create_dir_all(directory.0.join(BUCKET).join("obj").join(DATA_DIR)).unwrap();
    std::fs::create_dir_all(directory.0.join(BUCKET).join("deep/er/obj")).unwrap();

    assert_eq!(names(&drive, "", false).await, Vec::<String>::new());
    assert_eq!(names(&drive, "", true).await, Vec::<String>::new());
}
