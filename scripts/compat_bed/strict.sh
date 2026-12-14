# The failure rules of the compatibility bed. Sourced by the shell that runs it, before the parts.
#
# No command may fail unnoticed, also where bash would drop its status: a substitution in an argument, a job beside the
# others. A function called inside a condition runs without these rules, so the bed calls its functions plainly, puts its
# conditions on values it already holds, and reads no list from a process substitution, which has no status at all.
set -Eeuo pipefail
shopt -s inherit_errexit
trap 'strict_failed "$?" "$BASH_COMMAND" "${BASH_SOURCE[0]:-bed}:$LINENO"' ERR
trap 'exit 70' TERM

strict_failed() {
  echo "bed: exit status $1 at ${3##*/}: ${2:0:300}" >&2
  # inside a substitution or a job the status may go nowhere: the whole shell ends
  [ "$BASHPID" = "$$" ] || kill -TERM "$$" 2>/dev/null || true
}
