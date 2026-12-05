# CI/CD

GitHub Actions, two workflows: `.github/workflows/ci.yml` (pull requests, pushes to `main`, `v*` tags) and
`.github/workflows/nightly.yml` (schedule 01:23 UTC and manual dispatch). Every job that builds runs in the `silo-dev` container
through `scripts/dk.sh`, the same commands the owner runs by hand and `scripts/nightly_verify.sh` runs at night. The shared setup
(dev image from the buildx layer cache, cache directories, disk cleanup) is the composite action `.github/actions/dev-env`; the
small shell helpers are in `scripts/ci/`.

## Stages

Each stage needs the one before it. The gate jobs `static`, `unit`, `build` carry the stage's name and are the jobs to require in
branch protection; `smoke` and `coverage` are matrices.

```
static -> unit -> build -> smoke -------> publish
                   \                       ^
                    (unit) -> coverage ----+      coverage: push to main only
```

| stage | jobs (parallel inside the stage) | runs |
|---|---|---|
| 1 `static` | `static-code` | `cargo fmt --check` (advisory, see below), `cargo check --workspace --all-targets --locked` with `RUSTFLAGS=-D warnings`, `cargo clippy` + `scripts/clippy_ratchet.py` |
| | `static-arch` | script tests (`scripts/tests`), `archlint.py --cargo`, globals census, appstate / file size / glob import ratchets |
| | `static-audit` | `cargo audit` (`.cargo/audit.toml`), `cargo deny check` (`deny.toml`) |
| 2 `unit` | `unit-rust` | `cargo test --workspace --lib --locked --no-fail-fast` |
| | `unit-console` | `npm ci`, `npm test` in `frontend/` (node 22) |
| 3 `build` | `build-binary` | `cargo build --release --locked --bin s3lite` in the dev image, console `npm run build`; artifacts `s3lite-linux-x86_64` (binary, sha256) and `console-dist` |
| | `build-image` | `docker build -f docker/Dockerfile`, no push; starts the binary of the image |
| 4 `smoke` | matrix over `single chunked tls erasure dist admin core repl pools bitrot restart` | `scripts/smoke/run.sh <scenario>` against the release binary of stage 3; logs `.check/smoke_out` are uploaded when a scenario fails |
| 5 `coverage` | matrix `workspace`, `testkit`; push to `main` only; needs `unit` | `workspace`: one instrumented `--lib --branch` run (`scripts/cov_run.sh workspace`), then `scripts/ci/cov_check.py` holds every crate to its `arch/coverage/<crate>.json` (the exempt crate `s3lite-notify-adapters` is listed, not judged). `testkit`: its own `scripts/cov_run.sh pkg s3lite-testkit --unit`, because the workspace run unifies features and compiles code the crate alone does not |
| 6 `publish` | `publish`; push to `main` or a `v*` tag, only when `PUBLISH == 'true'`; needs `smoke` and `coverage` | build and push `docker/Dockerfile` to `ghcr.io/<owner>/<repo>` with `GITHUB_TOKEN`; tags `sha-<12 hex>` and, for a tag `v1.2.3`, `v1.2.3` and `1.2.3` |

The coverage run is the per-crate ratchet of `arch/coverage` made from one workspace build instead of one build per crate; the
per-crate loop (`scripts/cov_run.sh pkg <crate>` for every baseline) stays in the nightly run. On a tag push `coverage` is skipped
(the commit passed it on `main`) and `publish` does not wait for it; a failed coverage run on `main` blocks the publish.

## Repository settings

Variables (Settings, Secrets and variables, Actions, Variables):

| variable | effect | default |
|---|---|---|
| `CI_RUNNER` | the `runs-on` label of every job but the three gates (a single label, e.g. a custom label of a self-hosted runner) | `ubuntu-latest` |
| `PUBLISH` | `true` enables stage 6 | off |
| `CI_TARGET_CACHE` | `off` stops `actions/cache` from saving the cargo target directories (a self-hosted runner keeps them on its disk) | on |
| `FMT_ENFORCE` | `true` makes `cargo fmt --check` a gate; until then it is reported and does not fail the stage | off |

Permissions: the workflows run with `contents: read`; only the `publish` job gets `packages: write` (to push with `GITHUB_TOKEN`).
No secrets other than `GITHUB_TOKEN` are used. If `CI_RUNNER` names a self-hosted runner, set the repository's fork pull request
policy to require approval: a fork's pull request runs its code on that machine.

Runner needs: Docker, `python3`, `sudo` (hosted runner disk cleanup only), a runner version that supports node24 actions. The
instrumented coverage build and the debug test build need tens of GB of disk and several GB of RAM: a GitHub-hosted standard
runner is tight for them, use a larger or a self-hosted runner for `CI_RUNNER`. The `actions/cache` budget of a repository is 10 GB,
the target caches share it.

## Running a stage locally

Needs Docker and the dev image once: `docker build -f docker/dev.Dockerfile -t silo-dev docker`. On the shared build server prefix
the command with `scripts/dkr.sh`. Give a private target directory with `S3LITE_TARGET_SUBDIR=<name>` when other work runs.

| stage | command |
|---|---|
| static-code | `scripts/dk.sh cargo fmt --all -- --check`; `scripts/dk.sh env RUSTFLAGS="-D warnings" cargo check --workspace --all-targets --locked`; `scripts/dk.sh cargo clippy --workspace --all-targets --locked --message-format=json > .check/clippy.json && python3 scripts/clippy_ratchet.py .check/clippy.json` |
| static-arch | `python3 -m unittest discover -s scripts/tests -p 'test_*.py'`; `scripts/dk.sh cargo metadata --format-version 1 --no-deps --locked > .check/cargo_metadata.json && python3 scripts/archlint.py --cargo --metadata .check/cargo_metadata.json`; `python3 scripts/appstate/globals_census.py --check`; `python3 scripts/appstate_ratchet.py check`; `python3 scripts/file_size_ratchet.py check`; `python3 scripts/glob_import_ratchet.py check` |
| static-audit | `scripts/dk.sh cargo audit`; `scripts/dk.sh cargo deny check` |
| unit-rust | `scripts/dk.sh cargo test --workspace --lib --locked --no-fail-fast` |
| unit-console | `cd frontend && npm ci && npm test` |
| build-binary | `scripts/dk.sh cargo build --release --locked --bin s3lite`; `cd frontend && npm ci && npm run build` |
| build-image | `docker build -f docker/Dockerfile -t s3lite-ci-test .` |
| smoke | `SMOKE_RELEASE=1 scripts/smoke/run.sh build` once, then `SMOKE_RELEASE=1 scripts/smoke/run.sh <scenario>` |
| coverage | `COV_BRANCH=1 scripts/cov_run.sh workspace workspace && python3 scripts/ci/cov_check.py .check/cov/workspace.summary.json`; `COV_BRANCH=1 scripts/cov_run.sh pkg s3lite-testkit --unit`; one crate: `COV_BRANCH=1 scripts/cov_run.sh pkg <crate> --unit` |
| publish | `scripts/ci/image_tags.sh ghcr.io/<owner>/<repo>` prints the tags; the push itself is CI only |
| nightly | `NIGHTLY_COVERAGE=1 scripts/nightly_verify.sh` (all stages, logs in `.check/nightly`) |

`scripts/ci/cov_check.py --list` prints which crates the coverage stage judges, which are exempt and which have their own run.

## Not covered

- Deploy: there is no deploy target. The pipeline ends with the image in the registry (`PUBLISH`), nothing rolls it out.
- The smoke scenarios `interop` and `mixed` (and the `all2` group) need the Go reference server binary (`SMOKE_GO`); they are not run
  in CI or in the nightly run. `stress` and `adminsplit` are not in the CI matrix either.
- Only `linux/amd64` is built; no multi-arch image, no signing, no SBOM, no release notes or GitHub Release.
- `cargo fmt --check` does not gate until `FMT_ENFORCE=true`: the tree is not rustfmt-formatted (rustfmt wants to change tens of
  thousands of places), and reformatting it is a change of its own.
- The integration tests of the crates (`cargo test` without `--lib`) run only in the nightly run (`scripts/nightly_verify.sh`,
  `cargo test --workspace`), not per pull request.
