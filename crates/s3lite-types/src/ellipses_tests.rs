//! The `s3lite server` arguments: ellipses and list expansion, the erasure set size, the pool layouts of the command line
//! and of the config file.
use crate::cmd::endpoint_ellipses::{
    PoolArgs, build_disks_layout_from_conf_file, get_all_sets, get_divisible_size, get_set_indexes,
    get_total_sizes, merge_disks_layout_from_args, parse_endpoint_set,
};
use crate::prelude::Result;
use crate::reloc::layout::{DisksLayout, PoolDisksLayout, ServerCtxt};
use s3lite_s3client::pkg::set;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_kernel::domain::kernel::ellipses;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(ToString::to_string).collect()
}

fn all_sets(args: &[&str], set_drive_count: u64) -> Result<Vec<Vec<String>>, String> {
    get_all_sets(set_drive_count, &strings(args)).map_err(|error| error.to_string())
}

fn conf_layout(args: &[&str]) -> Result<PoolDisksLayout, String> {
    let pool = PoolArgs { args: strings(args), set_drive_count: 0 };
    build_disks_layout_from_conf_file(&[pool]).map(|mut layout| layout.pools.remove(0)).map_err(|error| error.to_string())
}

fn merged_with(args: &[&str], set_drive_count: u64) -> Result<DisksLayout, String> {
    let mut ctxt = ServerCtxt::default();
    merge_disks_layout_from_args(&strings(args), set_drive_count, &mut ctxt).map_err(|error| error.to_string())?;
    Ok(ctxt.layout)
}

fn merged(args: &[&str]) -> Result<DisksLayout, String> {
    merged_with(args, 0)
}

fn set_sizes(sets: &[Vec<String>]) -> Vec<usize> {
    sets.iter().map(Vec::len).collect()
}

#[test]
fn the_largest_symmetric_set_size_makes_the_fewest_sets() {
    let sets = all_sets(&["/mnt/d{1...4}"], 0).unwrap();
    assert_eq!(sets, vec![strings(&["/mnt/d1", "/mnt/d2", "/mnt/d3", "/mnt/d4"])]);
    let sets = all_sets(&["/mnt/d{1...32}"], 0).unwrap();
    assert_eq!(set_sizes(&sets), vec![16, 16]);
    let sets = all_sets(&["http://h{1...3}/d{1...4}"], 0).unwrap();
    assert_eq!(set_sizes(&sets), vec![12], "12 drives over 3 hosts: the last pattern spreads evenly by 2, 4 and 12");
    let sets = all_sets(&["http://h{1...2}/d{1...4}"], 0).unwrap();
    assert_eq!(sets[0][..4], strings(&["http://h1/d1", "http://h2/d1", "http://h1/d2", "http://h2/d2"])[..], "the left pattern runs fastest");
}

#[test]
fn a_custom_set_size_has_to_divide_the_drive_count() {
    let sets = all_sets(&["/mnt/d{1...16}"], 4).unwrap();
    assert_eq!(set_sizes(&sets), vec![4, 4, 4, 4]);
    assert_eq!(
        all_sets(&["/mnt/d{1...16}"], 5).unwrap_err(),
        "Invalid set drive count. Acceptable values for 16 number drives are [2 4 8 16]"
    );
    assert_eq!(all_sets(&["/mnt/d{1...4}"], 8).unwrap_err(), "Incorrect number of endpoints provided [/mnt/d{1...4}]");
}

#[test]
fn drive_counts_that_no_set_size_divides_or_spreads_are_refused() {
    let not_divisible = "Incorrect number of endpoints provided [/mnt/d{1...17}], number of drives 17 is not divisible by any \
                         supported erasure set sizes [2 3 4 5 6 7 8 9 10 11 12 13 14 15 16]";
    assert_eq!(all_sets(&["/mnt/d{1...17}"], 0).unwrap_err(), not_divisible);
    assert_eq!(
        all_sets(&["http://h{1...17}/d{1...2}"], 0).unwrap_err(),
        "No symmetric distribution detected with input endpoints provided [http://h{1...17}/d{1...2}], drives 34 cannot be spread \
         symmetrically by any supported erasure set sizes [2 3 4 5 6 7 8 9 10 11 12 13 14 15 16]"
    );
    assert_eq!(all_sets(&["/mnt/d{1...1}"], 0).unwrap_err(), "Incorrect number of endpoints provided [/mnt/d{1...1}]");
}

#[test]
fn set_indexes_split_every_pattern_size_by_the_common_set_size() {
    let args = strings(&["a", "b"]);
    assert_eq!(get_set_indexes(&args, &[16, 32], 0, &[]).unwrap(), vec![vec![16], vec![16, 16]], "the greatest common divisor of the sizes decides");
    assert_eq!(get_set_indexes(&args, &[16, 32], 8, &[]).unwrap(), vec![vec![8, 8], vec![8, 8, 8, 8]]);
    assert_eq!(get_divisible_size(&[24, 36]), 12);
    for (arguments, sizes) in [(Vec::new(), vec![4_u64]), (args.clone(), Vec::new())] {
        assert_eq!(get_set_indexes(&arguments, &sizes, 0, &[]).unwrap_err().to_string(), "Invalid arguments specified");
    }
    let patterns = [ellipses::find_ellipses_patterns("h{1...3}/d{1...4}").unwrap(), ellipses::find_ellipses_patterns("d{1...5}").unwrap()];
    assert_eq!(get_total_sizes(&patterns), vec![12, 5]);
}

#[test]
fn arguments_without_ellipses_form_one_set_and_may_not_repeat() {
    assert_eq!(all_sets(&["a", "b"], 0).unwrap(), vec![strings(&["a", "b"])]);
    assert_eq!(all_sets(&["a", "b", "c", "d"], 2).unwrap(), vec![strings(&["a", "b"]), strings(&["c", "d"])]);
    assert_eq!(all_sets(&["a"], 0).unwrap(), vec![strings(&["a"])], "one argument is a single drive");
    assert_eq!(all_sets(&["a", "b", "c"], 2).unwrap_err(), "Invalid set drive count. Acceptable values for 3 number drives are [3]");
    assert_eq!(all_sets(&["a", "a"], 0).unwrap_err(), "Input args ([a a]) has duplicate ellipses");
    assert_eq!(
        all_sets(&["/mnt/d{1...4}", "/mnt/d{1...4}"], 0).unwrap_err(),
        "Input args ([/mnt/d{1...4} /mnt/d{1...4}]) has duplicate ellipses"
    );
    assert_eq!(all_sets(&["/mnt/d{5...1}"], 0).unwrap_err(), "incorrect range start 5 cannot be bigger than end 1");
}

#[test]
fn an_endpoint_set_expands_its_patterns_once() {
    let mut set = parse_endpoint_set(0, &strings(&["/mnt/d{1...4}", "/mnt/e{1...4}"])).unwrap();
    assert_eq!(set.set_indexes, vec![vec![4], vec![4]]);
    let endpoints = set.get_endpoints();
    assert_eq!(endpoints.len(), 8);
    set.arg_patterns.clear();
    assert_eq!(set.get_endpoints(), endpoints, "the expansion is remembered");
    assert_eq!(set.get_value(), vec![endpoints[..4].to_vec(), endpoints[4..].to_vec()]);
}

#[test]
fn the_command_line_without_any_ellipses_is_one_legacy_pool() {
    let layout = merged(&["/mnt/a", "/mnt/b"]).unwrap();
    assert!(layout.legacy);
    assert_eq!((layout.pools[0].cmdline.as_str(), layout.pools[0].layout.clone()), ("/mnt/a /mnt/b", vec![strings(&["/mnt/a", "/mnt/b"])]));
}

#[test]
fn every_ellipses_argument_of_the_command_line_is_a_pool() {
    let layout = merged(&["/mnt/d{1...4}", "/mnt/e{1...8}"]).unwrap();
    assert!(!layout.legacy);
    let pools: Vec<(&str, Vec<usize>)> = layout.pools.iter().map(|pool| (pool.cmdline.as_str(), set_sizes(&pool.layout))).collect();
    assert_eq!(pools, vec![("/mnt/d{1...4}", vec![4]), ("/mnt/e{1...8}", vec![8])]);
}

#[test]
fn the_set_drive_count_of_the_environment_applies_to_every_pool() {
    let layout = merged_with(&["/mnt/d{1...16}", "/mnt/e{1...8}"], 4).unwrap();
    let pools: Vec<Vec<usize>> = layout.pools.iter().map(|pool| set_sizes(&pool.layout)).collect();
    assert_eq!(pools, vec![vec![4; 4], vec![4; 2]]);
    assert_eq!(merged_with(&["/mnt/a", "/mnt/b", "/mnt/c", "/mnt/d"], 2).unwrap().pools[0].layout.len(), 2, "also without ellipses");
}

#[test]
fn the_command_line_refuses_what_cannot_become_a_pool() {
    assert_eq!(merged(&[]).unwrap_err(), "Invalid arguments specified");
    assert_eq!(
        merged(&["/mnt/d{1...4}", "/mnt/e1"]).unwrap_err(),
        "all args must have ellipses for pool expansion (Invalid arguments specified) args: [/mnt/d{1...4} /mnt/e1]"
    );
    assert!(merged(&["/mnt/d{1...17}"]).unwrap_err().contains("is not divisible by any supported erasure set sizes"));
    assert_eq!(merged(&["a", "a"]).unwrap_err(), "Input args ([a a]) has duplicate ellipses");
}

#[test]
fn a_config_file_pool_lists_its_drives_by_disk_and_names_itself_by_their_hash() {
    let layout = conf_layout(&["http://h{1...2}/d{1...2}"]).unwrap();
    assert_eq!(layout.layout, vec![strings(&["http://h1/d1", "http://h2/d1", "http://h1/d2", "http://h2/d2"])]);
    assert_eq!(layout.cmdline, "hash:ce4eb72c84d2f996");
    assert_eq!(conf_layout(&["a", "b"]).unwrap().cmdline, "hash:65f708ca92d04a61");
    assert_eq!(conf_layout(&["http://h1/d1", "http://h1/d2"]).unwrap().cmdline, "hash:d6991afcb1aa0573", "the same node is listed once");
}

#[test]
fn a_config_file_pool_takes_lists_ellipses_and_plain_arguments() {
    let hosts = conf_layout(&["http://h{1,2}/d1", "http://h{3,4}/d2"]).unwrap();
    assert_eq!(hosts.layout, vec![strings(&["http://h1/d1", "http://h2/d1", "http://h3/d2", "http://h4/d2"])]);
    let drives = conf_layout(&["http://h1/d{1,2}"]).unwrap();
    assert_eq!(drives.layout, vec![strings(&["http://h1/d1", "http://h1/d2"])]);
    let paths = conf_layout(&["/mnt/d1", "/mnt/d2"]).unwrap();
    assert_eq!(paths.layout, vec![strings(&["/mnt/d1", "/mnt/d2"])]);
    let wide = conf_layout(&["http://h{1...17}/d{1...2}"]).unwrap();
    assert_eq!(set_sizes(&wide.layout), vec![2; 17], "every node's disks are listed in turn, a set takes two of them");
    assert_eq!(wide.layout[8], strings(&["http://h17/d1", "http://h1/d2"]));
}

#[test]
fn a_config_file_pool_needs_the_same_number_of_disks_on_every_node_and_one_kind_of_node() {
    assert_eq!(conf_layout(&["http://h1/d1", "http://h2/d{1...2}"]).unwrap_err(), "number of disks per node does not match");
    assert_eq!(conf_layout(&["/mnt/d1", "http://h/d2"]).unwrap_err(), "all arguments must but either single node or distributed");
    for unparsable in ["%zz", "%zz{a,b}", "%zz{1...2}"] {
        assert!(conf_layout(&[unparsable]).unwrap_err().contains("invalid URL escape"), "{unparsable}");
    }
    assert_eq!(conf_layout(&["http://h{5...1}/d1"]).unwrap_err(), "incorrect range start 5 cannot be bigger than end 1");
    let seventeen: Vec<String> = (1..=17).map(|disk| format!("/mnt/d{disk}")).collect();
    let seventeen: Vec<&str> = seventeen.iter().map(String::as_str).collect();
    assert!(conf_layout(&seventeen).unwrap_err().contains("number of drives 17 is not divisible"));
    assert!(conf_layout(&["http://{a,b}/d{1...2}"]).unwrap_err().starts_with("invalid ellipsis format in"));
    assert_eq!(conf_layout(&[]).unwrap_err(), "Invalid arguments specified", "a pool without any argument used to loop forever");
    assert_eq!(build_disks_layout_from_conf_file(&[]).unwrap_err().to_string(), "Invalid arguments specified");
}
