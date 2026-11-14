# Bucket replication (sourced by features_suite.sh): servers A (s3lite-feat-ra) -> B (s3lite-feat-rb), rule on A.
A=s3lite-feat-ra B=s3lite-feat-rb AV=s3lite-feat-repl-av BV=s3lite-feat-repl-bv
GEN_A=$F/gen_a.tar GEN_B=$F/gen_b.tar

repl_run() { # repl_run <label> <kindA> <kindB> <a-tar> <b-tar>
  local label="$1" ka="$2" kb="$3"
  load_tar "$4" $AV; load_tar "$5" $BV
  srv "$kb" $B $BV || return 1
  srv "$ka" $A $AV || { stop $B repl_${label}_b; return 1; }
  fadm $A target-ls rsrc > $F/$label.targets.json 2>&1
  py features/repl.py check http://$A:9000 http://$B:9000 /chk/feat_out/repl/$label.json
  fadm $A repl-mrf rsrc > $F/$label.mrf.json 2>&1
  fadm $A repl-diff rsrc > $F/$label.diff.json 2>&1
  # peer down: PUTs must queue (PENDING/FAILED) and heal once it is back
  docker stop -t 30 $B >/dev/null
  py features/repl.py offline http://$A:9000
  docker start $B >/dev/null; wait_ready $B 120
  py features/repl.py heal http://$A:9000 http://$B:9000 /chk/feat_out/repl/$label.heal.json
  stop $A repl_${label}_a; stop $B repl_${label}_b
  export_vol $AV "$F/${label}_a.tar"; export_vol $BV "$F/${label}_b.tar"
  rmvols $AV $BV
}

for ph in $PHASES; do
  case $ph in
  gen)
    newvol $AV; newvol $BV
    srv go $B $BV || exit 1
    srv go $A $AV || exit 1
    py features/repl.py mkbuckets http://$A:9000 http://$B:9000
    arn1=$(fadm $A target-set rsrc $B:9000 $AK $SK rdst false | python3 -c 'import sys,json;print(json.load(sys.stdin)["result"])')
    arn2=$(fadm $A target-set rsrc2 $B:9000 $AK $SK rdst2 false | python3 -c 'import sys,json;print(json.load(sys.stdin)["result"])')
    echo "arns: $arn1 $arn2"
    py features/repl.py gen http://$A:9000 http://$B:9000 "$arn1" "$arn2" || echo "GEN: not converged"
    fadm $A target-ls rsrc > $F/gen.targets.json 2>&1
    stop $A repl_gen_a; stop $B repl_gen_b
    export_vol $AV $GEN_A; export_vol $BV $GEN_B; rmvols $AV $BV ;;
  go) repl_run go go go $GEN_A $GEN_B ;;
  ra) repl_run ra rust go $GEN_A $GEN_B ;;
  rb) repl_run rb go rust $GEN_A $GEN_B ;;
  ga) repl_run ga go go $F/ra_a.tar $F/ra_b.tar ;;
  gb) repl_run gb go go $F/rb_a.tar $F/rb_b.tar ;;
  diff) diffrec repl go ra; diffrec repl go rb ;;
  esac
done
