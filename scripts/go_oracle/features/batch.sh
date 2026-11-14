# Batch jobs (sourced by features_suite.sh): replicate / expire / keyrotate jobs run on server P (Go or Rust); replicate target Q is Go.
P=s3lite-feat-bp Q=s3lite-feat-bq PV=s3lite-feat-batch-pv QV=s3lite-feat-batch-qv
GEN_P=$F/gen_p.tar GEN_Q=$F/gen_q.tar

batch_run() { # batch_run <label> <go|rust> <p-tar> <q-tar>
  local label="$1" kind="$2"
  load_tar "$3" $PV; load_tar "$4" $QV
  srv go $Q $QV || return 1
  srv "$kind" $P $PV || { stop $Q batch_${label}_q; return 1; }
  py features/batch.py state http://$P:9000 http://$Q:9000 /chk/feat_out/batch/$label.before.json
  for job in replicate expire keyrotate; do
    fadm $P batch-start /py/features/batch/$job.yaml > $F/$label.$job.start.json 2>&1
    local id; id=$(python3 -c "import json,sys;print(json.load(open('$F/$label.$job.start.json')).get('result',{}).get('id',''))")
    echo "$job job id: $id"
    [ -n "$id" ] && fadm $P batch-wait "$id" 120 > $F/$label.$job.status.json 2>&1
    [ -n "$id" ] && fadm $P batch-describe "$id" > $F/$label.$job.describe.json 2>&1
  done
  fadm $P batch-ls > $F/$label.ls.json 2>&1
  sleep 3
  py features/batch.py state http://$P:9000 http://$Q:9000 /chk/feat_out/batch/$label.json
  stop $P batch_${label}_p; stop $Q batch_${label}_q
  export_vol $PV "$F/${label}_p.tar"; export_vol $QV "$F/${label}_q.tar"
  rmvols $PV $QV
}

for ph in $PHASES; do
  case $ph in
  gen)
    newvol $PV; newvol $QV
    srv go $Q $QV || exit 1
    srv go $P $PV || exit 1
    py features/batch.py mkq http://$Q:9000
    py features/batch.py gen http://$P:9000
    stop $P batch_gen_p; stop $Q batch_gen_q
    export_vol $PV $GEN_P; export_vol $QV $GEN_Q; rmvols $PV $QV ;;
  go)     batch_run go go $GEN_P $GEN_Q ;;
  rust)   batch_run rust rust $GEN_P $GEN_Q ;;
  gorust) batch_run gorust go $F/rust_p.tar $F/rust_q.tar ;;
  diff)   diffrec batch go rust; diffrec batch go gorust ;;
  esac
done
