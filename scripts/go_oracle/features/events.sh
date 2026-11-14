# Event notifications (sourced by features_suite.sh): webhook target (python receiver in a container) with a persistent queue dir.
G=s3lite-feat-ev SINK=s3lite-feat-sink GV=s3lite-feat-ev-gv QV=s3lite-feat-ev-qv
EVARGS=(-v $QV:/evq)

sink_start() { # sink_start <file>
  docker rm -f $SINK >/dev/null 2>&1; rm -f "$1"
  docker run -d --name $SINK --network $NET -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" s3lite-oracle-py python -u /py/features/webhook_sink.py "/chk/${1#.check/}" >/dev/null
  sleep 2
}
sink_stop() { docker rm -f $SINK >/dev/null 2>&1; }
qls() { docker run --rm -v $QV:/q:ro alpine sh -c 'cd /q && find . -type f | sed "s/[0-9a-f]\{8\}-[0-9a-f-]\{27\}/<uuid>/g" | sort | uniq -c'; }

ev_run() { # ev_run <label> <go|rust> <g-tar> <q-tar>
  local label="$1" kind="$2"
  load_tar "$3" $GV; load_tar "$4" $QV
  qls > $F/$label.queue_before.txt
  sink_start $F/$label.sink.jsonl
  srv "$kind" $G $GV "${EVARGS[@]}" || { sink_stop; return 1; }
  sleep 20   # replay of the spooled events
  py features/events.py collect /chk/feat_out/events/$label.sink.jsonl /chk/feat_out/events/$label.replay.json
  qls > $F/$label.queue_after_replay.txt
  rm -f $F/$label.sink.jsonl; sink_stop; sink_start $F/$label.sink.jsonl
  py features/events.py ops http://$G:9000
  py features/events.py collect /chk/feat_out/events/$label.sink.jsonl /chk/feat_out/events/$label.json
  fadm $G cfg-get notify_webhook > $F/$label.cfg.json 2>&1
  # spool again (sink down) for the next server to replay
  sink_stop
  py features/events.py spool http://$G:9000
  stop $G ev_$label
  qls > $F/$label.queue_end.txt
  export_vol $GV "$F/${label}_g.tar"; export_vol $QV "$F/${label}_q.tar"
  rmvols $GV $QV
}

for ph in $PHASES; do
  case $ph in
  gen)
    newvol $GV; newvol $QV
    sink_start $F/gen.sink.jsonl
    srv go $G $GV "${EVARGS[@]}" || exit 1
    fadm $G cfg-set "notify_webhook:feat endpoint=http://$SINK:8080/ queue_dir=/evq queue_limit=10000" | tee $F/gen.cfgset.json
    stop $G ev_gen0
    srv go $G $GV "${EVARGS[@]}" || exit 1
    py features/events.py conf http://$G:9000
    sink_stop
    py features/events.py spool http://$G:9000
    stop $G ev_gen
    qls > $F/gen.queue.txt; cat $F/gen.queue.txt
    export_vol $GV $F/gen_g.tar; export_vol $QV $F/gen_q.tar; rmvols $GV $QV ;;
  go)     ev_run go go $F/gen_g.tar $F/gen_q.tar ;;
  rust)   ev_run rust rust $F/gen_g.tar $F/gen_q.tar ;;
  gorust) ev_run gorust go $F/rust_g.tar $F/rust_q.tar ;;
  cfg)    # config parity of every notification / identity / kms target: help text and default values, Go vs Rust
    for kind in go rust; do
      newvol $GV; srv $kind $G $GV || exit 1
      mkdir -p $F/cfg_$kind
      for sub in notify_webhook notify_amqp notify_kafka notify_mqtt notify_mysql notify_nats notify_nsq notify_postgres notify_redis notify_elasticsearch                  identity_openid identity_ldap identity_tls identity_plugin policy_opa policy_plugin lambda_webhook logger_webhook audit_webhook audit_kafka                  api scanner heal storage_class ilm batch cache subnet callhome; do
        fadm $G cfg-help $sub > $F/cfg_$kind/$sub.help.json 2>&1
        fadm $G cfg-get $sub > $F/cfg_$kind/$sub.get.json 2>&1
      done
      stop $G ev_cfg_$kind; rmvols $GV
    done
    diff -r $F/cfg_go $F/cfg_rust > $F/cfg.diff.txt; wc -l $F/cfg.diff.txt; head -80 $F/cfg.diff.txt ;;
  diff)   diffrec events go rust; diffrec events go gorust ;;
  esac
done
