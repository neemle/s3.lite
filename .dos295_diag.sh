#!/usr/bin/env bash
# TEMPORARY (DOS-295): runs the hanging test in the dev container and prints what its threads do when it does not finish.
SCOPE="$1"; filter="$2"
cargo test $SCOPE --lib --locked --no-fail-fast --no-run 2>&1 | tail -3
echo "nproc=$(nproc) filter=$filter"
cargo test $SCOPE --lib --locked --no-fail-fast -- "$filter" --nocapture > /tmp/t.log 2>&1 &
job=$!
for i in $(seq 1 60); do sleep 5; kill -0 $job 2>/dev/null || break; done
if kill -0 $job 2>/dev/null; then
  echo "=== still running after 300 s"
  for p in /proc/[0-9]*; do
    case "$(tr "\0" " " < $p/cmdline 2>/dev/null)" in */out/s3lite_*)
      for t in $p/task/*; do echo "thread $(cat $t/comm) state $(awk '{print $3, "cpu", $14+$15}' $t/stat) wchan $(cat $t/wchan) syscall $(cut -d' ' -f1 $t/syscall 2>/dev/null)"; done ;;
    esac
  done
  pkill -f /out/s3lite_ || kill $job
fi
wait $job; echo "exit=$?"
tail -c 6000 /tmp/t.log
