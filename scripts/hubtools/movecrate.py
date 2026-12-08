"""Move stems of the core `cmd` namespace into a new hub crate that sits above the core.
usage: movecrate.py <short> "<description>" <stem> [<stem> ...]    (stem: dir or file name under core src/cmd, e.g. iam_store or iam_revision_index.rs)
"""
import os, re, subprocess, sys

BS = chr(92)
REPO = os.path.abspath(os.environ.get('HUBS_REPO', '.')).replace(chr(92), '/')
CORE = REPO + '/crates/s3lite-service-core'
short, desc = sys.argv[1], sys.argv[2]
stems = sys.argv[3:]
name = 's3lite-' + short
crate = REPO + '/crates/' + name
os.makedirs(crate + '/src', exist_ok=True)


def read(p):
    return open(p, encoding='utf8', newline='').read()


def write(p, t):
    open(p, 'w', encoding='utf8', newline='').write(t)


modrs = read(CORE + '/src/cmd/mod.rs')
env_lines = []
for line in modrs.split('\n'):
    s = line.strip()
    if re.match(r'^(pub\s+)?use [^;]*;$', s) and not re.match(r'^(pub(\(crate\))?\s+)?use [a-z_0-9]+::\*;$', s) :
        env_lines.append(s)
    elif re.match(r'^use [^;]*;$', s):
        env_lines.append(s)
# multi-line use blocks
for m in re.finditer(r'^use s3lite_types::reloc::\{[^}]*\};', modrs, re.M):
    pass

mods = []
for st in stems:
    base = st[:-3] if st.endswith('.rs') else st
    mods.append(base)
    src = CORE + '/src/cmd/' + st
    dst = crate + '/src/' + st
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    if os.path.isdir(src) and os.path.exists(src + '.rs'):
        pass
    if not os.path.exists(src):
        continue
    subprocess.check_call(['git', 'mv', src, dst], cwd=REPO)
    # companion file stem.rs next to a dir stem (Rust 2018 module file)
    if not st.endswith('.rs') and os.path.exists(CORE + '/src/cmd/' + st + '.rs'):
        subprocess.check_call(['git', 'mv', CORE + '/src/cmd/' + st + '.rs', crate + '/src/' + st + '.rs'], cwd=REPO)

# drop the mod lines from the core
lines = modrs.split('\n')
out = []
dropped = 0
for line in lines:
    s = line.strip()
    drop = False
    for b in mods:
        if re.match(r'^(pub(\(crate\))?\s+)?mod %s;$' % re.escape(b), s) or re.match(r'^(pub(\(crate\))?\s+)?use %s::\*;$' % re.escape(b), s):
            drop = True
            break
    if drop:
        dropped += 1
    else:
        out.append(line)
write(CORE + '/src/cmd/mod.rs', '\n'.join(out))
print('dropped', dropped, 'mod lines')

# the private environment: take every `use` statement (also multi-line) of the core mod.rs that is not a `pub use x::*` of a stem
envtext = []
for m in re.finditer(r'^(pub\s+)?use ([^;]*?);', modrs, re.S | re.M):
    stmt = m.group(0)
    path = m.group(2).strip()
    if re.match(r'^[a-z_0-9]+::\*$', path) and not path.startswith('s3lite'):
        continue  # stem re-export
    if path.startswith('lowered'):
        continue
    stmt = stmt.replace('use crate::', 'use s3lite_service_core::')
    if stmt.startswith('pub use'):
        stmt = stmt[4:]
    envtext.append(stmt)
core_toml = read(CORE + '/Cargo.toml')
deps = core_toml.split('[dependencies]')[1].split('[dev-dependencies]')[0]
devdeps = core_toml.split('[dev-dependencies]')[1].split('[lints]')[0]
toml = '''[package]
name = "%s"
description = "%s"
license.workspace = true
version.workspace = true
edition.workspace = true
rust-version.workspace = true
publish = false

[dependencies]
s3lite-service-core = { path = "../s3lite-service-core" }
%s
[dev-dependencies]
%s
[lints]
workspace = true
''' % (name, desc, deps.strip() + '\n', devdeps.strip() + '\n')
write(crate + '/Cargo.toml', toml)

lib = '''//! %s (rank R7): %s
//!
//! Peeled off the core by the hub-ports work (DOS-101..106): the stems moved here keep their Go-port layout and find the
//! names of the core `cmd` namespace through the environment below; the core reaches this crate only through the traits of
//! `s3lite-ports::hubs` (installed in the process state by the composition root).
#![warn(unused_must_use)]
#![recursion_limit = "256"]

// Name environment of the core `cmd` namespace.
%s
pub use s3lite_service_core::cmd::*;
pub use s3lite_service_core::{admin_types, domain, envs, internal, pkg, ports, s3_client, sio, kes_client};
pub use s3lite_grid::{impl_round_tripper_inherent, impl_round_tripper_msgp, impl_round_tripper_serde};
pub mod prelude {
    pub use s3lite_service_core::prelude::*;
}
/// The old `crate::cmd::...` paths of the moved stems.
pub mod cmd {
    pub use super::*;
}

%s
''' % (name, desc, '\n'.join(envtext), '\n'.join('pub mod %s;\npub use %s::*;' % (b, b) for b in mods))
write(crate + '/src/lib.rs', lib)
print('crate', name, 'created with', len(mods), 'stems')
