#!/usr/bin/env bash
# Steps of .github/workflows/ci.yml whose verdict is shell logic, run as the runner runs them (bash -eo pipefail).
. "$(dirname "$0")/lib.sh"

# step <name>: the `run: |` block of the step of that name
step() {
  awk -v name="      - name: $1" '{ sub(/\r$/, "") }
    $0 == name { found = 1; next }
    found && /^      - / { exit }
    found && /^        run: \|/ { body = 1; next }
    body { sub(/^          /, ""); print }' "$SCRIPTS/../.github/workflows/ci.yml"
}

# job_tree <exit code of main_compare.sh>: sets JOB to a tree with a stand-in for the comparison and the step over it
job_tree() {
  JOB=$(mktemp -d "$TMP/job.XXXXXX")
  mkdir -p "$JOB/scripts/ci" "$JOB/.check"
  printf '#!/usr/bin/env bash\necho verdict\nexit %d\n' "$1" >"$JOB/scripts/ci/main_compare.sh"
  chmod +x "$JOB/scripts/ci/main_compare.sh"
  step "Same failure on main, or new on this branch" >"$JOB/step.sh"
}
compare_step() { (cd "$JOB" && GITHUB_STEP_SUMMARY="$JOB/summary" bash -eo pipefail step.sh) >"$JOB/out" 2>&1; CODE=$?; }

test_the_comparison_step_takes_the_verdict_of_the_script() {
  job_tree 0; has step main_compare.sh "$(cat "$JOB/step.sh")"
  compare_step; eq passed 0 "$CODE"
  has summary verdict "$(cat "$JOB/summary")"
  job_tree 1; compare_step; eq failed 1 "$CODE"
}
test_the_comparison_step_fails_when_its_table_cannot_be_written() {
  job_tree 0
  mkdir "$JOB/.check/compare.md"
  compare_step; eq "a passing comparison with no table" 1 "$((CODE != 0))"
}

run_tests
