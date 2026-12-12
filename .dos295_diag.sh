#!/usr/bin/env bash
# TEMPORARY (DOS-295): the workspace unit run with a watchdog that prints what the threads of a silent test binary do.
cargo test --workspace --lib --locked --no-fail-fast > /tmp/t.log 2>&1 &
job=$!
last=0; quiet=0
while kill -0 $job 2>/dev/null; do
  sleep 30
  now=$(stat -c %s /tmp/t.log)
  running=$(ls -l /proc/[0-9]*/exe 2>/dev/null | grep -c '/out/s3lite_')
  if [ "$now" = "$last" ] && [ "$running" -gt 0 ]; then quiet=$((quiet+1)); else quiet=0; fi
  last=$now
  if [ $quiet -ge 10 ]; then
    echo "=== no output for 300 s"
    grep 'has been running' /tmp/t.log | tail -5
    for p in /proc/[0-9]*; do
      case "$(readlink $p/exe 2>/dev/null)" in */out/s3lite_*)
        echo "--- $(readlink $p/exe)"
        for t in $p/task/*; do echo "thread $(cat $t/comm) state $(awk '{print $3, "cpu", $14+$15}' $t/stat) wchan $(cat $t/wchan) syscall $(cut -d' ' -f1 $t/syscall 2>/dev/null)"; done
        kill ${p#/proc/} ;;
      esac
    done
    quiet=0
  fi
done
wait $job; echo "exit=$?"
grep -E 'has been running|test result: FAILED|\.\.\. FAILED|panicked|^error' /tmp/t.log | head -150
