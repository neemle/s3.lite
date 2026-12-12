#!/usr/bin/env bash
# TEMPORARY (DOS-295): the health probe test over and over, built as in the workspace run, with its output shown.
cargo test --workspace --lib --locked --no-run 2>&1 | tail -1
for i in $(seq 1 400); do
  cargo test --workspace --lib --locked -- a_storage_health_probe --nocapture > /tmp/t.log 2>&1 &
  job=$!
  for k in $(seq 1 600); do kill -0 $job 2>/dev/null || break; sleep 0.2; done
  if kill -0 $job 2>/dev/null; then
    echo "=== HUNG in iteration $i"
    for p in /proc/[0-9]*; do
      case "$(readlink $p/exe 2>/dev/null)" in */out/s3lite_*)
        echo "--- $(readlink $p/exe)"
        for t in $p/task/*; do echo "thread $(cat $t/comm) state $(awk '{print $3, "cpu", $14+$15}' $t/stat) wchan $(cat $t/wchan) syscall $(cut -d' ' -f1 $t/syscall 2>/dev/null)"; done
        kill ${p#/proc/} ;;
      esac
    done
    grep -B5 -A25 -E 'panicked|running 1 test|has been running' /tmp/t.log | tail -80
    kill $job 2>/dev/null
    break
  fi
  wait $job || { echo "=== FAILED in iteration $i"; grep -A25 -E 'panicked' /tmp/t.log | head -60; break; }
done
echo "iterations done: $i"
