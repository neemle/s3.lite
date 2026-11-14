# Tiering (sourced by features_suite.sh). Go server G with an S3 tier WARM -> second Go server T (bucket tierb).
G=s3lite-feat-g T=s3lite-feat-tier
GV=s3lite-feat-tier-gv TV=s3lite-feat-tier-tv
GEN_G=$F/gen_g.tar GEN_T=$F/gen_t.tar

tier_run() { # tier_run <label> <go|rust> <g-tar> <t-tar> <mutate>
  local label="$1" kind="$2" gtar="$3" ttar="$4" mut="$5"
  load_tar "$gtar" $GV; load_tar "$ttar" $TV
  srv go $T $TV || return 1
  srv "$kind" $G $GV || { stop $T "tier_${label}_t"; return 1; }
  py features/tier.py check http://$G:9000 http://$T:9000 /chk/feat_out/tier/$label.json $mut
  fadm $G tier-ls > $F/$label.tierls.json 2>&1
  fadm $G tier-verify WARM > $F/$label.tierverify.json 2>&1
  fadm $G tier-stats > $F/$label.tierstats.json 2>&1
  stop $G tier_${label}_g; stop $T tier_${label}_t
  export_vol $GV "$F/${label}_g.tar"; export_vol $TV "$F/${label}_t.tar"
  scripts/go_oracle/xldump.sh "$F/${label}_g.tar" "$F/$label.xlmeta.json" >/dev/null 2>&1
  rmvols $GV $TV
}

for ph in $PHASES; do
  case $ph in
  gen)
    newvol $GV; newvol $TV
    srv go $T $TV || exit 1
    py - <<'PYEOF'
from common import client
client("http://s3lite-feat-tier:9000", "featroot", "featrootsecret").create_bucket(Bucket="tierb")
PYEOF
    srv go $G $GV || exit 1
    fadm $G tier-add-s3 WARM http://$T:9000 tierb pfx/ $AK $SK us-east-1 | tee $F/gen.tieradd.json
    py features/tier.py gen http://$G:9000 || echo "GEN: not all transitioned"
    fadm $G tier-ls > $F/gen.tierls.json 2>&1
    stop $G tier_gen_g; stop $T tier_gen_t
    export_vol $GV $GEN_G; export_vol $TV $GEN_T; rmvols $GV $TV
    scripts/go_oracle/xldump.sh $GEN_G $F/gen.xlmeta.json >/dev/null 2>&1 ;;
  go)     tier_run go go $GEN_G $GEN_T --mutate ;;
  rust)   tier_run rust rust $GEN_G $GEN_T --mutate ;;
  gorust) tier_run gorust go $F/rust_g.tar $F/rust_t.tar "" ;;
  diff)   diffrec tier go rust; diffrec tier go gorust ;;
  esac
done
