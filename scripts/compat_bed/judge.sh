#!/usr/bin/env bash
# The judgements of the compatibility bed over JSON files; the rules are in bed.jq. Each command prints what it found as
# JSON and exits 1 when that fails the bed, 2 when it cannot judge.
#
#   judge.sh structure <original drive structure> <our drive structure>    differences without a stated reason
#   judge.sh look <reader kind> <label> <older look> <look>                differences nothing accepts
#   judge.sh writers <{"original":{..},"ours":{..}}> <key>...              records missing or different between writers
#   judge.sh tier <record> <true|false: with a KMS> <account part>...     what is wrong with the tier configuration
#   judge.sh site <state JSON> <{"siteA":id,"siteB":id}> <site> <true|false: edited>   what is wrong with a site's state
#   judge.sh document <record> [<{deployment id: name}>]                  the comparable form of a JSON record
set -euo pipefail
shopt -s inherit_errexit
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

die() { echo "judge.sh: $1" >&2; exit 2; }
# bed <jq arguments...>: jq with the rules of bed.jq at hand (a program starts with: include "bed";)
bed() { jq -c -L "$HERE" "$@"; }
# input files must exist and hold exactly one JSON value
one() {
  local values
  [ -f "$1" ] || die "no file $1"
  values=$(jq -s length "$1" 2>/dev/null) || values=
  [ "$values" = 1 ] || die "$1 is not one JSON value"
}
# an observation that saw nothing is equal to any other that saw nothing
observed() {
  local seen
  one "$1"
  seen=$(jq 'type == "object" and any(.[]; . != {}) and .buckets != {} and .identities != {}' "$1") || seen=
  [ "$seen" = true ] || die "$1 holds no observation"
}
# prints the list of findings; empty passes
verdict() {
  local found
  found=$(bed "$@") || die "the judgement failed"
  printf '%s\n' "$found"
  [ "$found" = '[]' ]
}

command=${1:-}
shift || true
case $command in
  structure)
    [ $# = 2 ] || die "structure <original> <ours>"
    one "$1"; one "$2"
    verdict -n --slurpfile a "$1" --slurpfile b "$2" \
      'include "bed"; [structure_differences($a[0]; $b[0]; "")] | unexplained' ;;
  look)
    [ $# = 4 ] || die "look <reader> <label> <older> <look>"
    observed "$3"; observed "$4"
    verdict -n --arg reader "$1" --arg seen "$2" --slurpfile a "$3" --slurpfile b "$4" \
      'include "bed"; [differences($a[0]; $b[0]; "")] | unexpected($reader; $seen)' ;;
  writers)
    [ $# -ge 2 ] || die "writers <file> <key>..."
    one "$1"
    file=$1
    shift
    verdict -n --slurpfile w "$file" 'include "bed"; $w[0] | writers_differ($ARGS.positional)' --args "$@" ;;
  tier)
    [ $# -ge 3 ] || die "tier <record> <with kms> <account part>..."
    one "$1"
    record=$1 with_kms=$2
    shift 2
    verdict -n --slurpfile r "$record" --argjson kms "$with_kms" \
      'include "bed"; $r[0] | tier_problems($ARGS.positional; $kms)' --args "$@" ;;
  site)
    [ $# = 4 ] || die "site <state> <ids> <site> <edited>"
    one "$1"
    verdict --argjson ids "$2" --arg site "$3" --argjson edited "$4" \
      'include "bed"; site_problems($ids; $site; $edited)' "$1" ;;
  document)
    [ $# -ge 1 ] || die "document <record> [ids]"
    one "$1"
    ids=${2:-}
    [ -n "$ids" ] || ids='{}'
    bed --argjson ids "$ids" 'include "bed"; document($ids)' "$1" ;;
  *) die "unknown command '$command'" ;;
esac
