use super::{Pair, told};
use s3lite_ports::ports::storage::StorageAPI;

fn names(vols: Vec<s3lite_types::cmd::VolInfo>) -> Vec<String> {
    let mut names: Vec<String> = vols.into_iter().map(|vol| vol.name).collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_volume_is_made_once_and_only_with_a_name_that_is_long_enough() {
    let pair = Pair::new();
    for name in ["bucket", "bucket", "ab", "", "..", "a/b/c"] {
        let old = pair.old.make_vol(&pair.ctx, name.to_string()).await;
        let new = pair.new.make_vol(&pair.ctx, name.to_string()).await;
        assert_eq!(told(&old), told(&new), "{name:?}");
    }
}

#[tokio::test]
async fn volumes_are_made_in_bulk_and_the_first_failure_ends_it() {
    let pair = Pair::new();
    let sets = [vec!["aaa", "bbb", "aaa"], vec!["ccc", "x", "ddd"]];
    for set in sets {
        let volumes: Vec<String> = set.iter().map(ToString::to_string).collect();
        let old = pair.old.make_vol_bulk(&pair.ctx, volumes.clone()).await;
        let new = pair.new.make_vol_bulk(&pair.ctx, volumes).await;
        assert_eq!(told(&old), told(&new), "{set:?}");
    }
    let old = names(pair.old.list_vols(&pair.ctx).await.unwrap());
    let new = names(pair.new.list_vols(&pair.ctx).await.unwrap());
    assert_eq!(old, new);
}

#[tokio::test]
async fn volumes_are_listed_and_stat() {
    let pair = Pair::new();
    for name in ["bucket", "other"] {
        pair.old.make_vol(&pair.ctx, name.to_string()).await.unwrap();
        pair.new.make_vol(&pair.ctx, name.to_string()).await.unwrap();
    }
    let old = names(pair.old.list_vols(&pair.ctx).await.unwrap());
    let new = names(pair.new.list_vols(&pair.ctx).await.unwrap());
    assert_eq!(old, new);
    for name in ["bucket", "missing", ".."] {
        let old = pair.old.stat_vol(&pair.ctx, name.to_string()).await;
        let new = pair.new.stat_vol(&pair.ctx, name.to_string()).await;
        assert_eq!(told(&old), told(&new), "{name:?}");
        if let (Ok(old), Ok(new)) = (old, new) {
            assert_eq!(old.name, new.name);
            assert_ne!(old.created, Default::default());
            assert_ne!(new.created, Default::default());
        }
    }
}

#[tokio::test]
async fn a_volume_is_deleted_when_empty_or_by_force() {
    let pair = Pair::new();
    for name in ["empty", "filled", "forced"] {
        pair.old.make_vol(&pair.ctx, name.to_string()).await.unwrap();
        pair.new.make_vol(&pair.ctx, name.to_string()).await.unwrap();
    }
    for name in ["filled", "forced"] {
        pair.old.write_all(&pair.ctx, name.to_string(), "file".to_string(), b"x".to_vec()).await.unwrap();
        pair.new.write_all(&pair.ctx, name.to_string(), "file".to_string(), b"x".to_vec()).await.unwrap();
    }
    for (name, force) in [("empty", false), ("filled", false), ("missing", false), ("forced", true), ("empty", true)] {
        let old = pair.old.delete_vol(&pair.ctx, name.to_string(), force).await;
        let new = pair.new.delete_vol(&pair.ctx, name.to_string(), force).await;
        assert_eq!(told(&old), told(&new), "{name} {force}");
    }
    let old = names(pair.old.list_vols(&pair.ctx).await.unwrap());
    let new = names(pair.new.list_vols(&pair.ctx).await.unwrap());
    assert_eq!(old, new);
}
