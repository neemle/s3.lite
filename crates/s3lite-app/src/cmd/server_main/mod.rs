//! PORT OF go-src/cmd/server-main.go (1205 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod server_flags_tests;
#[cfg(test)]
mod merge_server_ctxt_from_config_file_tests;
#[cfg(test)]
mod set_global_internode_interface_tests;
#[cfg(test)]
mod server_main_tests;
#[cfg(test)]
mod new_object_layer_tests;

mod server_config;
mod initialize_server;
mod io_write_closer;
mod os_stderr;
mod write_closer_writer;

pub(crate) use server_config::{
    config_common_to_srv_ctx, fatal_server_config_error, merge_server_ctxt_from_config_file,
    server_cmd_args, server_handle_cmd_args,
};
pub(crate) use initialize_server::{
    create_object_layer, get_server_listen_addrs, init_config_subsystem, initialize_log_rotate,
    initialize_server_config, listen_addresses, refuse_foreign_volumes, server_main,
    set_global_internode_interface, supervise,
};
pub use io_write_closer::IoWriteCloser;
pub(crate) use os_stderr::OsStderr;
pub(crate) use write_closer_writer::WriteCloserWriter;

use initialize_server::{net_join_host_port};
