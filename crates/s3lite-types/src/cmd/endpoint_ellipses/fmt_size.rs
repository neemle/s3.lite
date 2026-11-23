use crate::cmd::endpoint_ellipses::endpoints_list_ext::EndpointsListExt;
use s3lite_urlkit as url;
use crate::domain::types::typed_errors::RequestError;
use crate::prelude::{Error, Result};
use crate::s3_client::pkg::set;
use crate::internal::config;
use crate::pkg::ellipses;
use anyhow::anyhow;
use crate::cmd::endpoint::{EndpointCtx, EndpointServerPools, PoolEndpoints, create_pool_endpoints};
use crate::cmd::setup_type::SetupType;
use crate::reloc::layout::{DisksLayout, PoolDisksLayout, ServerCtxt};
use crate::cmd::endpoint_ellipses::EndpointSet;
use crate::cmd::endpoint_ellipses::SET_SIZES;
use crate::cmd::endpoint_ellipses::EndpointsList;

// This file implements and supports ellipses pattern for
// `s3lite server` command line arguments.

// helpers for Go's fmt %s / %d on slices ("[a b c]")
pub(super) fn fmt_slice_s(values: &[String]) -> String {
    format!("[{}]", values.join(" "))
}

pub(super) fn fmt_slice_d(values: &[u64]) -> String {
    format!("[{}]", values.iter().map(std::string::ToString::to_string).collect::<Vec<_>>().join(" "))
}

// getDivisibleSize - returns a greatest common divisor of
// all the ellipses sizes.
pub fn get_divisible_size(total_sizes: &[u64]) -> u64 {
    let gcd = |mut x: u64, mut y: u64| -> u64 {
        while y != 0 {
            let remainder = x % y;
            x = y;
            y = remainder;
        }
        x
    };
    let mut result = total_sizes[0];
    for i in 1..total_sizes.len() {
        result = gcd(result, total_sizes[i]);
    }
    result
}

// isSymmetricSeqLen - whether a pattern of seqLen entries is spread evenly by sets of size ss.
fn is_symmetric_seq_len(ss: u64, seq_len: u64) -> bool {
    if seq_len > ss {
        seq_len.is_multiple_of(ss)
    } else {
        ss % seq_len == 0
    }
}

// possibleSetCountsWithSymmetry returns symmetrical setCounts based on the
// input argument patterns, the symmetry calculation is to ensure that
// we also use uniform number of drives common across all ellipses patterns.
fn possible_set_counts_with_symmetry(set_counts: &[u64], arg_patterns: &[ellipses::ArgPattern]) -> Vec<u64> {
    // The symmetry of the last pattern of the last argument decides. With no arg patterns, it is expected that
    // user knows the right symmetry, so either ellipses patterns are provided (recommended) or no ellipses patterns.
    let last_seq_len = arg_patterns.iter().flat_map(|arg_pattern| arg_pattern.iter()).last().map(|pattern| pattern.seq.len() as u64);
    set_counts.iter().copied().filter(|&set_size| last_seq_len.is_none_or(|seq_len| is_symmetric_seq_len(set_size, seq_len))).collect()
}

// invalidNumberOfEndpoints - the config error for an endpoints count which cannot form erasure sets.
fn invalid_number_of_endpoints(message: &str) -> Error {
    config::err_invalid_number_of_erasure_endpoints(None).msg(message).into()
}

// notDivisibleBySetSizes - the error for a drive count without any supported erasure set size.
fn not_divisible_by_set_sizes(args: &[String], common_size: u64) -> Error {
    invalid_number_of_endpoints(&format!(
        "Incorrect number of endpoints provided {}, number of drives {} is not divisible by any supported \
         erasure set sizes {}",
        fmt_slice_s(args),
        common_size,
        fmt_slice_d(&SET_SIZES)
    ))
}

// possibleSetCounts - the supported set sizes which divide setSize.
fn possible_set_counts(set_size: u64) -> Vec<u64> {
    SET_SIZES.iter().copied().filter(|&size| set_size.is_multiple_of(size)).collect()
}

// customSetSize - custom set drive count allows to override automatic distribution.
// only meant if you want to further optimize drive distribution.
fn custom_set_size(common_size: u64, set_counts: &[u64], set_drive_count: u64) -> Result<u64> {
    if !set_counts.contains(&set_drive_count) {
        let message = format!(
            "Invalid set drive count. Acceptable values for {} number drives are {}",
            common_size,
            fmt_slice_d(set_counts)
        );
        return Err(config::err_invalid_erasure_set_size(None).msg(&message).into());
    }

    // No automatic symmetry calculation expected, user is on their own
    Ok(set_drive_count)
}

// symmetricSetSize - the automatic set size out of the set counts with symmetry accounted for.
fn symmetric_set_size(
    args: &[String],
    common_size: u64,
    set_counts: &[u64],
    arg_patterns: &[ellipses::ArgPattern],
) -> Result<u64> {
    // Returns possible set counts with symmetry.
    let set_counts = possible_set_counts_with_symmetry(set_counts, arg_patterns);

    // The set counts are in ascending order and each divides the drive count, the largest one makes the fewest sets.
    let Some(&largest) = set_counts.last() else {
        return Err(invalid_number_of_endpoints(&format!(
            "No symmetric distribution detected with input endpoints provided {}, drives {} cannot be spread \
             symmetrically by any supported erasure set sizes {}",
            fmt_slice_s(args),
            common_size,
            fmt_slice_d(&SET_SIZES)
        )));
    };

    // Final set size with all the symmetry accounted for.
    Ok(largest)
}

// getSetIndexes returns list of indexes which provides the set size
// on each index, this function also determines the final set size
// The final set size has the affinity towards choosing smaller
// indexes (total sets)
pub(crate) fn get_set_indexes(args: &[String], total_sizes: &[u64], set_drive_count: u64, arg_patterns: &[ellipses::ArgPattern]) -> Result<Vec<Vec<u64>>> {
    if total_sizes.len() == 0 || args.len() == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    // Check if totalSize has minimum range upto setSize
    if total_sizes.iter().any(|&total_size| total_size < SET_SIZES[0] || total_size < set_drive_count) {
        let message = format!("Incorrect number of endpoints provided {}", fmt_slice_s(args));
        return Err(invalid_number_of_endpoints(&message));
    }

    let common_size = get_divisible_size(total_sizes);
    let set_counts = possible_set_counts(common_size);
    if set_counts.len() == 0 {
        return Err(not_divisible_by_set_sizes(args, common_size));
    }

    let set_size: u64 = if set_drive_count > 0 {
        custom_set_size(common_size, &set_counts, set_drive_count)?
    } else {
        symmetric_set_size(args, common_size, &set_counts, arg_patterns)?
    };

    Ok(total_sizes.iter().map(|&total_size| vec![set_size; (total_size / set_size) as usize]).collect())
}

// Return the total size for each argument patterns.
pub(crate) fn get_total_sizes(arg_patterns: &[ellipses::ArgPattern]) -> Vec<u64> {
    let mut total_sizes: Vec<u64> = Vec::new();
    for arg_pattern in arg_patterns.iter() {
        let mut total_size: u64 = 1;
        for pattern in arg_pattern.iter() {
            total_size *= pattern.seq.len() as u64;
        }
        total_sizes.push(total_size);
    }
    total_sizes
}

// Parses all arguments and returns an endpointSet which is a collection
// of endpoints following the ellipses pattern, this is what is used
// by the object layer for initializing itself.
pub(crate) fn parse_endpoint_set(set_drive_count: u64, args: &[String]) -> Result<EndpointSet> {
    let mut endpoint = EndpointSet::default();
    let mut arg_patterns: Vec<ellipses::ArgPattern> = Vec::with_capacity(args.len());
    for arg in args.iter() {
        let patterns = match ellipses::find_ellipses_patterns(arg) {
            Ok(parsed) => parsed,
            Err(perr) => {
                return Err(config::err_invalid_erasure_endpoints(None).msg(&perr.to_string()).into());
            }
        };
        arg_patterns.push(patterns);
    }

    endpoint.set_indexes = match get_set_indexes(args, &get_total_sizes(&arg_patterns), set_drive_count, &arg_patterns) {
        Ok(value) => value,
        Err(error) => {
            return Err(config::err_invalid_erasure_endpoints(None).msg(&error.to_string()).into());
        }
    };

    endpoint.arg_patterns = arg_patterns;

    Ok(endpoint)
}

// GetAllSets - parses all ellipses input arguments, expands them into
// corresponding list of endpoints chunked evenly in accordance with a
// specific set size.
// For example: {1...64} is divided into 4 sets each of size 16.
// This applies to even distributed setup syntax as well.
pub(crate) fn get_all_sets(set_drive_count: u64, args: &[String]) -> Result<Vec<Vec<String>>> {
    let arg_refs: Vec<&str> = args.iter().map(std::string::String::as_str).collect();
    let set_args: Vec<Vec<String>> = if !ellipses::has_ellipses(&arg_refs) {
        // Check if we have more one args.
        let set_indexes: Vec<Vec<u64>> = if args.len() > 1 {
            get_set_indexes(args, &[args.len() as u64], set_drive_count, &[])?
        } else {
            // We are in FS setup, proceed forward.
            vec![vec![args.len() as u64]]
        };
        let set = EndpointSet {
            endpoints: args.to_vec(),
            set_indexes: set_indexes,
            ..Default::default()
        };
        set.get_value()
    } else {
        let set = parse_endpoint_set(set_drive_count, args)?;
        set.get_value()
    };

    let mut unique_args = set::new_string_set();
    for sargs in set_args.iter() {
        for arg in sargs.iter() {
            if unique_args.includes(arg) {
                return Err(config::err_invalid_erasure_endpoints(None)
                    .msgf(format!("Input args ({}) has duplicate ellipses", fmt_slice_s(args)))
                    .into());
            }
            unique_args.add_entry(arg);
        }
    }

    Ok(set_args)
}

// addArgToEndpointsList - expands one argument (list, ellipses or plain) into the endpoints list.
pub(super) fn add_arg_to_endpoints_list(list: &mut EndpointsList, arg: &str) -> Result<()> {
    if ellipses::has_list(arg) {
        let patterns = ellipses::find_list_patterns(arg)?;
        for exp in patterns.expand() {
            for endpoint in exp.iter() {
                list.add(endpoint)?;
            }
        }
    } else if ellipses::has_ellipses(&[arg]) {
        let patterns = ellipses::find_ellipses_patterns(arg)?;
        for exp in patterns.expand() {
            list.add(&exp.join(""))?;
        }
    } else {
        list.add(arg)?;
    }
    Ok(())
}
