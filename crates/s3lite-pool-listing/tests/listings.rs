//! Listings of a server: objects and prefixes in pages, versions with their delete markers, and the walk of a bucket.

use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectLayer, ObjectOptions, WalkOptions};
use s3lite_ports::ports::object::{BucketPrefix, ListObjectsArgs, ListObjectsV2Args, ListVersionsArgs};
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::ObjectInfo;

const KEYS: [&str; 5] = ["a/one", "a/two", "b/deep/three", "c", "d"];

fn names(objects: &[ObjectInfo]) -> Vec<&str> {
    objects.iter().map(|object| object.name.as_str()).collect()
}

fn page<'a>(prefix: &'a str, marker: &'a str, delimiter: &'a str, max_keys: i32) -> ListObjectsArgs<'a> {
    ListObjectsArgs {
        bucket: "bucket",
        prefix,
        marker,
        delimiter,
        max_keys,
    }
}

/// The server reads its identity providers and plugins from the environment: a test takes none from its caller.
fn without_caller_settings() {
    static CLEARED: std::sync::Once = std::sync::Once::new();
    CLEARED.call_once(|| {
        // the variable prefix of the original server, whose name no Rust source holds
        let original = include_str!("../../../tests/fixtures/vendor_compat.txt").lines().find_map(|line| line.strip_prefix("env_prefix ")).expect("the fixture names the prefix");
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            let stem = text.trim_start_matches('_');
            if ["S3LITE_", "SILO_", original]
                .iter()
                .any(|prefix| stem.starts_with(prefix))
            {
                // SAFETY: every test of this binary comes here before it starts a server, and waits until this is done
                unsafe { std::env::remove_var(&name) };
            }
        }
    });
}

async fn server(tag: &str) -> TestServer {
    without_caller_settings();
    TestServer::start(tag).await
}

/// What tells two entries of a listing of versions apart.
fn entries(objects: &[ObjectInfo]) -> Vec<(&str, &str, bool)> {
    objects
        .iter()
        .map(|object| (object.name.as_str(), object.version_id.as_str(), object.delete_marker))
        .collect()
}

async fn filled(tag: &str) -> TestServer {
    let server = server(tag).await;
    server.make_bucket("bucket").await;
    for key in KEYS {
        server.put_object("bucket", key, b"x").await;
    }
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn objects_and_prefixes_are_listed_in_pages() {
    let server = filled("listing-pages").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let list = |args| objects.list_objects(&ctx, args);
    let all = list(page("", "", "", 100)).await.expect("listed");
    assert_eq!((names(&all.objects), all.is_truncated), (KEYS.to_vec(), false));
    let top = list(page("", "", "/", 100)).await.expect("listed");
    assert_eq!(
        (names(&top.objects), &top.prefixes[..]),
        (vec!["c", "d"], &["a/".to_string(), "b/".to_string()][..])
    );
    let first = list(page("", "", "/", 1)).await.expect("listed");
    assert_eq!(
        (&first.prefixes[..], first.is_truncated),
        (&["a/".to_string()][..], true)
    );
    let next = list(page("", &first.next_marker, "/", 2)).await.expect("listed");
    assert_eq!(
        (&next.prefixes[..], names(&next.objects)),
        (&["b/".to_string()][..], vec!["c"])
    );
    let below = list(page("a/", "a/one", "", 100)).await.expect("listed");
    assert_eq!(names(&below.objects), ["a/two"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_nothing_and_a_single_key_are_not_truncated() {
    let server = filled("listing-edges").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let list = |args| objects.list_objects(&ctx, args);
    let none = list(page("", "", "", 0)).await.expect("listed");
    assert!(none.objects.is_empty() && !none.is_truncated);
    let exact = list(page("c", "", "", 1)).await.expect("listed");
    assert_eq!(names(&exact.objects), ["c"]);
    assert!(
        list(page("absent", "", "", 10))
            .await
            .expect("listed")
            .objects
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_second_form_of_listing_continues_by_its_token() {
    let server = filled("listing-tokens").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let mut token = String::new();
    let mut seen = Vec::new();
    for _ in 0..KEYS.len() {
        let args = ListObjectsV2Args {
            bucket: "bucket",
            prefix: "",
            continuation_token: &token,
            delimiter: "",
            max_keys: 2,
            fetch_owner: false,
            start_after: "a/one",
        };
        let listed = objects.list_objects_v2(&ctx, args).await.expect("listed");
        seen.extend(listed.objects.iter().map(|object| object.name.clone()));
        if !listed.is_truncated {
            break;
        }
        token = listed.next_continuation_token;
    }
    assert_eq!(seen, KEYS[1..]);
}

fn versions<'a>(marker: &'a str, version_marker: &'a str, max_keys: i32) -> ListVersionsArgs<'a> {
    ListVersionsArgs {
        bucket: "bucket",
        prefix: "",
        marker,
        version_marker,
        delimiter: "",
        max_keys,
    }
}

/// A versioned bucket with a key written twice and a key written once and removed.
async fn with_versions(tag: &str) -> TestServer {
    let server = server(tag).await;
    let versioning = MakeBucketOptions {
        versioning_enabled: true,
        ..Default::default()
    };
    server.make_bucket_with("bucket", versioning).await;
    let versioned = || ObjectOptions {
        versioned: true,
        ..Default::default()
    };
    for key in ["kept", "kept", "removed"] {
        server.put_object_with("bucket", key, b"x", versioned()).await;
    }
    server
        .delete_object("bucket", "removed", versioned())
        .await
        .expect("a delete marker");
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn versions_and_delete_markers_are_listed_in_pages() {
    let server = with_versions("listing-versions").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let all = objects
        .list_object_versions(&ctx, versions("", "", 100))
        .await
        .expect("listed");
    assert_eq!(names(&all.objects), ["kept", "kept", "removed", "removed"]);
    assert_eq!(all.objects.iter().filter(|object| object.delete_marker).count(), 1);
    let first = objects
        .list_object_versions(&ctx, versions("", "", 1))
        .await
        .expect("listed");
    assert!(first.is_truncated);
    let args = versions(&first.next_marker, &first.next_version_id_marker, 100);
    let rest = objects.list_object_versions(&ctx, args).await.expect("listed");
    assert_eq!(entries(&first.objects), entries(&all.objects)[..1]);
    assert_eq!(entries(&rest.objects), entries(&all.objects)[1..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_key_is_walked_but_not_listed() {
    let server = with_versions("listing-walked").await;
    let objects = server.objects();
    let ctx = Ctx::background();
    let plain = objects.list_objects(&ctx, page("", "", "", 100)).await.expect("listed");
    assert_eq!(names(&plain.objects), ["kept"]);
    assert_eq!(walked(&*objects, false).await.len(), 4);
    assert_eq!(walked(&*objects, true).await, ["kept", "removed"]);
}

async fn walked(objects: &dyn ObjectLayer, latest_only: bool) -> Vec<String> {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(16);
    let options = WalkOptions {
        latest_only,
        ..Default::default()
    };
    let scope = BucketPrefix::new("bucket", "");
    objects
        .walk(&Ctx::background(), scope, sender, options)
        .await
        .expect("walking");
    let mut names = Vec::new();
    while let Some(found) = receiver.recv().await {
        assert!(found.err.is_none(), "{:?}", found.err);
        names.push(found.item.name);
    }
    names
}
