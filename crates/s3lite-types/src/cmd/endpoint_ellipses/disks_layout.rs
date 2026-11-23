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
use crate::cmd::endpoint_ellipses::fmt_size::{add_arg_to_endpoints_list, fmt_slice_s, get_all_sets};
use crate::cmd::endpoint_ellipses::endpoints_list::EndpointsList;
use crate::cmd::endpoint_ellipses::pool_args::PoolArgs;

// pushDisksAtIndex - appends the disk number `i` of every node to `eps`.
// Returns true once a node has no disk number `i` anymore.
fn push_disks_at_index(nodes: &EndpointsList, i: usize, eps: &mut Vec<String>) -> Result<bool> {
    let mut stopping = false;
    for node in nodes.iter() {
        if node.disks.len() <= i {
            stopping = true;
            continue;
        }
        if stopping {
            return Err(anyhow!("number of disks per node does not match"));
        }
        eps.push(node.disks[i].clone());
    }
    Ok(stopping)
}

// poolLayoutFromArgs - the disks layout of one pool of the config file.
fn pool_layout_from_args(list: &PoolArgs) -> Result<PoolDisksLayout> {
    let mut endpoints_list: EndpointsList = Vec::new();
    for arg in list.args.iter() {
        add_arg_to_endpoints_list(&mut endpoints_list, arg)?;
    }

    if endpoints_list.is_empty() {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    let mut eps: Vec<String> = Vec::new();
    let mut i = 0;
    while !push_disks_at_index(&endpoints_list, i, &mut eps)? {
        i += 1;
    }

    let single_node = endpoints_list.iter().any(|node| node.node_name == "");
    if single_node && endpoints_list.iter().any(|node| node.node_name != "") {
        return Err(anyhow!("all arguments must but either single node or distributed"));
    }

    let set_args = get_all_sets(list.set_drive_count, &eps)?;

    let mut hasher = xxhash_rust::xxh64::Xxh64::new(0);
    for argument in set_args.iter().flatten() {
        hasher.update(argument.as_bytes());
    }

    Ok(PoolDisksLayout {
        cmdline: format!("hash:{:016x}", hasher.digest()),
        layout: set_args,
    })
}

// buildDisksLayoutFromConfFile supports with and without ellipses transparently.
pub fn build_disks_layout_from_conf_file(pools: &[PoolArgs]) -> Result<DisksLayout> {
    let mut layout = DisksLayout::default();
    if pools.len() == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    for list in pools.iter() {
        layout.pools.push(pool_layout_from_args(list)?);
    }
    Ok(layout)
}

// mergeDisksLayoutFromArgs supports with and without ellipses transparently; `set_drive_count` (0: automatic) is the
// erasure set drive count the environment asks for.
pub fn merge_disks_layout_from_args(args: &[String], set_drive_count: u64, ctxt: &mut ServerCtxt) -> Result<()> {
    if args.len() == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    let mut ok = true;
    for arg in args.iter() {
        ok = ok && !ellipses::has_ellipses(&[arg.as_str()]);
    }

    let mut set_args: Vec<Vec<String>>;

    // None of the args have ellipses use the old style.
    if ok {
        set_args = get_all_sets(set_drive_count, args)?;
        ctxt.layout = DisksLayout {
            legacy: true,
            pools: vec![PoolDisksLayout { layout: set_args, cmdline: args.join(" ") }],
        };
        return Ok(());
    }

    for arg in args.iter() {
        if !ellipses::has_ellipses(&[arg.as_str()]) {
            // TODO: support SNSD deployments to be decommissioned in future
            return Err(anyhow!(
                "all args must have ellipses for pool expansion ({}) args: {}",
                RequestError::InvalidArgument,
                fmt_slice_s(args)
            ));
        }
        set_args = get_all_sets(set_drive_count, &[arg.clone()])?;
        ctxt.layout.pools.push(PoolDisksLayout { cmdline: arg.clone(), layout: set_args });
    }
    Ok(())
}

// CreateServerEndpoints - validates and creates new endpoints from input args, supports
// both ellipses and without ellipses transparently.
pub fn create_server_endpoints(
    server_addr: &str,
    pool_args: &[PoolDisksLayout],
    legacy: bool,
    server: &EndpointCtx,
) -> Result<(EndpointServerPools, SetupType)> {
    let mut endpoint_server_pools = EndpointServerPools::default();
    if pool_args.len() == 0 {
        return Err(anyhow::Error::new(RequestError::InvalidArgument));
    }

    let (pool_endpoints, setup_type) = create_pool_endpoints(server_addr, pool_args, server)?;

    for (i, endpoint_list) in pool_endpoints.into_iter().enumerate() {
        endpoint_server_pools.add_entry(PoolEndpoints {
            legacy: legacy,
            set_count: pool_args[i].layout.len() as usize,
            drives_per_set: pool_args[i].layout[0].len() as usize,
            endpoints: endpoint_list,
            platform: format!("OS: {} | Arch: {}", std::env::consts::OS, std::env::consts::ARCH),
            cmd_line: pool_args[i].cmdline.clone(),
            ..Default::default()
        })?;
    }

    Ok((endpoint_server_pools, setup_type))
}
