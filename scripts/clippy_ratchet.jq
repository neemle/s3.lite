# Counting and judging of scripts/clippy_ratchet.sh. Input (jq -Rn): the lines of `cargo clippy --message-format=json`.
# Arguments: $base (the baseline object, {} when there is none).
# Output: {excluded, counts, base} ; the script formats it.

def lints: [
  "clippy::too_many_arguments",
  "clippy::cognitive_complexity",
  "clippy::too_many_lines",
  "clippy::excessive_nesting",
  # naming rule (spec e33e3ca3): single letter identifiers outside clippy.toml `allowed-idents-below-min-chars`, and scopes
  # with many of them
  "clippy::min_ident_chars",
  "clippy::many_single_char_names",
  # rustc lint (baseline 0): an un-awaited future or an ignored Result is never acceptable, see tests/lint_must_use.rs.
  "unused_must_use"
];

# Ratchet key of a source file: the first two path components below `src/` (root package: `src/cmd/<stem>`), and for a
# workspace crate the same two components below its `src/` (`crates/<name>/src/<a>/<b>`). Shorter paths are kept whole.
def module_of:
  (gsub("\\\\"; "/") | split("/")) as $parts
  | (if $parts[0] == "crates" then 5 else 3 end) as $depth
  | (if ($parts | length) > $depth then $parts[0:$depth] else $parts end) | join("/");

# Never counted: absolute paths (build output outside the tree) and `tests/` directories below a `src/` directory
# (out-of-line `#[cfg(test)]` modules). Integration-test sources (`tests/*.rs`, `crates/<name>/tests/**`) ARE counted.
def is_excluded:
  (gsub("\\\\"; "/") | split("/")) as $parts
  | startswith("/") or (($parts | index(["src"]) != null) and ($parts[0:-1] | index(["tests"]) != null));

reduce (inputs | (fromjson? // empty) | objects | select(.reason == "compiler-message") | .message
        | {code: (.code.code? // null), span: ([.spans[]? | select(.is_primary)] | first)}
        | select(.span != null) | select(.code as $code | lints | index([$code]) != null)) as $found
  ({excluded: 0, seen: {}, counts: {}};
   if ($found.span.file_name | is_excluded) then .excluded += 1
   else
     # one diagnostic per (lint, file, position): `--all-targets` compiles a library twice (lib + lib test)
     ([$found.code, $found.span.file_name, $found.span.line_start, $found.span.column_start] | tojson) as $where
     | if .seen[$where] then . else .seen[$where] = true | .counts["\($found.span.file_name | module_of)|\($found.code)"] += 1 end
   end)
| {excluded, counts, base: $base, lints: lints}
