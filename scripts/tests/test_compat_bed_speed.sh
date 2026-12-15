#!/usr/bin/env bash
# The compatibility bed is fast where that costs no comparison: a repeated read starts no process beyond curl and the
# parsers, and the data groups of the first write run side by side with their operations listed as before. The server,
# `aws` and `curl` are stand-ins.
. "$(dirname "$0")/lib.sh"
BED=$SCRIPTS/compat_bed

mkdir -p "$TMP/bin" "$TMP/only"
# a curl of builtins alone, so that it runs where PATH holds nothing else
cat >"$TMP/bin/curl" <<'EOF'
#!/bin/bash
headers= body=
while [ $# -gt 0 ]; do
  case $1 in -D) headers=$2; shift ;; -o) body=$2; shift ;; esac
  shift
done
[ "$headers" = /dev/null ] || printf '%s\r\n' "$(<"$FAKE/headers")" >"$headers"
[ ! -f "$FAKE/body" ] || printf '%s' "$(<"$FAKE/body")" >"$body"
printf 200
EOF
cat >"$TMP/bin/aws" <<'EOF'
#!/usr/bin/env bash
out=; for last; do out=$last; done
case " $* " in
  *" head-object "*) echo '{"ContentLength":6,"Metadata":{}}' ;;
  *" get-object "*) cat "$FAKE/body" >"$out"; echo '{"ContentLength":6,"Metadata":{}}' ;;
  *) echo '{}' ;;
esac
EOF
chmod +x "$TMP/bin/curl" "$TMP/bin/aws"
cp "$TMP/bin/curl" "$TMP/only/curl"
for tool in jq iconv; do ln -s "$(command -v "$tool")" "$TMP/only/$tool"; done
export FAKE=$TMP

# strict <script>: the script in a shell set up as the bed sets itself up, the parts of the bed sourced
strict() {
  rm -rf "${TMP:?}/ctx" "$TMP/calls"
  mkdir -p "$TMP/ctx"
  printf 'HTTP/1.1 200 OK\nContent-Length: 6' >"$TMP/headers"
  run env PATH="$TMP/bin:$PATH" BED="$BED" CALLS="$TMP/calls" PAYLOADS="$TMP" CTX="$TMP/ctx" OPS="$TMP/ctx/ops" \
    ONLY="$TMP/only" ENDPOINT=https://127.0.0.1:9000 bash -c '
      set -euo pipefail
      . "$BED/strict.sh"
      for part in client payload server admin data observe; do . "$BED/$part.sh"; done
      '"$1"
}

test_a_repeated_head_or_get_starts_curl_and_jq_alone() {
  printf 'abcdef' >"$TMP/body"
  strict 'twice() {
      head_object "$ENDPOINT" a:b bucket "sp ace/ü" --version-id "v+1" >"$CTX/$1"
      read_back get-object "$ENDPOINT" a:b bucket key "$CTX/got" --range bytes=0-5 >>"$CTX/$1"
    }
    twice first
    PATH=$ONLY; hash -r
    twice second
    echo "$(<"$CTX/first")"; echo "$(<"$CTX/second")"'
  eq "the same answers both times" "0 $(printf '%s\n' '{"ContentLength":6,"Metadata":{}}' '{"ContentLength":6,"Metadata":{}}' \
    '{"ContentLength":6,"Metadata":{}}' '{"ContentLength":6,"Metadata":{}}')" "$CODE $OUT"
  eq "each counted, the CLI once a kind" "2 cli 4 curl" \
    "$(cut -f1 "$TMP/calls" | sort | uniq -c | awk '{ printf "%s %s ", $1, $2 }' | sed 's/ $//')"
}

test_a_repeated_xml_read_starts_curl_and_the_parsers_alone() {
  printf '<Tagging><TagSet/></Tagging>' >"$TMP/body"
  strict 'twice() { read_xml "$ENDPOINT" a:b "/bucket?tagging" xml get-bucket-tagging --bucket bucket >"$CTX/$1"; }
    twice first
    PATH=$ONLY; hash -r
    twice second
    echo "$(<"$CTX/first") $(<"$CTX/second")"'
  eq "the same answer both times" '0 {"TagSet":""} {"TagSet":""}' "$CODE $OUT"
}

test_a_read_never_sees_the_body_of_the_one_before() {
  rm -f "$TMP/body"
  strict 'printf older >"$CTX/got"
    read_curl get-object "$ENDPOINT" a:b bucket key "$CTX/got" >/dev/null
    echo "$(wc -c <"$CTX/got")"'
  eq "no body is an empty body" "0 0" "$CODE $OUT"
}

test_names_are_encoded_as_jq_encodes_them() {
  . "$BED/client.sh"
  local name
  for name in 'a b' 'folder/' 'uni/ünï/コード/файл' "!*'()" 'sp ace+plus%25pct&amp=eq?#;,@$:[]' '~-_.' '' $'tab\there' \
    'RkQ3+/9a=='; do
    eq "value $name" "$(jq -rn --arg value "$name" '$value | @uri')" "$(url_value "$name")"
    eq "path $name" "$(jq -rn --arg key "$name" '$key | split("/") | map(@uri) | join("/")')" "$(url_path "$name")"
  done
}

GROUPS_STUBS='PHASES=$CTX/phases
  for group in versions locking encrypted compressed; do eval "data_$group() { result $group ok; }"; done
  data_settings() { result settings ok; : >"$CTX/settings"; }'

test_the_data_groups_of_the_first_write_run_side_by_side() {
  strict "$GROUPS_STUBS"'
    # the first group ends only after the last one ran
    data_plain() {
      local i
      for ((i = 0; i < 200; i++)); do [ ! -f "$CTX/settings" ] || break; sleep 0.05; done
      [ -f "$CTX/settings" ]
      result plain ok
    }
    write_initial
    cut -f1 "$OPS" | tr "\n" " "'
  eq "operations in the order of the groups" "0 plain versions locking encrypted compressed settings " "$CODE $OUT"
  eq "timed in the order of the groups, whichever ended first" "plain versions locking encrypted compressed settings " \
    "$(sed -n 's/^.*data group: \([a-z]*\)\t.*$/\1/p' "$TMP/ctx/phases" | tr '\n' ' ')"
}

test_a_failed_data_group_leaves_no_writer_behind() {
  # a group whose writing is a program of its own, as the AWS CLI is
  cat >"$TMP/writer" <<'EOW'
: >"$1/started"
sleep 2
: >"$1/late"
EOW
  strict "$GROUPS_STUBS"'
    SERVER_PIDS=()
    trap stop_leftovers EXIT
    data_plain() { bash "${ONLY%/only}/writer" "$CTX"; result plain ok; }
    data_versions() {
      local i
      for ((i = 0; i < 200; i++)); do [ ! -f "$CTX/started" ] || break; sleep 0.05; done
      false
    }
    write_initial'
  CHECKS=$((CHECKS + 1))
  [ "$CODE" != 0 ] || fail "a failed group went unnoticed: $OUT"
  sleep 3
  CHECKS=$((CHECKS + 1))
  [ -f "$TMP/ctx/started" ] || fail "the writer never started"
  CHECKS=$((CHECKS + 1))
  [ ! -f "$TMP/ctx/late" ] || fail "the writer of another group wrote after the case had ended"
}

test_a_data_group_that_fails_stops_the_bed() {
  strict "$GROUPS_STUBS"'
    data_plain() { result plain ok; }
    data_locking() { false; }
    write_initial
    echo reached'
  CHECKS=$((CHECKS + 1))
  case $CODE:$OUT in 0:* | *reached*) fail "it went on: $CODE $OUT" ;; esac
}


test_a_read_in_a_substitution_leaves_no_directory_behind() {
  printf '<Tagging><TagSet/></Tagging>' >"$TMP/body"
  strict 'export TMPDIR=$CTX/tmp
    mkdir "$TMPDIR"
    a=$(head_object "$ENDPOINT" a:b bucket key)
    b=$(read_xml "$ENDPOINT" a:b "/bucket?tagging" xml get-bucket-tagging --bucket bucket)
    c=$(read_back get-object "$ENDPOINT" a:b bucket key "$CTX/got")
    ls -A "$TMPDIR" | wc -l'
  eq "nothing left" "0 0" "$CODE $OUT"
}
run_tests
