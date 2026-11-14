# Site replication (sourced by features_suite.sh): two sites S1 / S2 (sr-add), IAM + bucket metadata + data sync in both directions.
S1=s3lite-feat-s1 S2=s3lite-feat-s2 V1=s3lite-feat-site-v1 V2=s3lite-feat-site-v2
POL='{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::siteb/*"]}]}'

site_iam() { # site_iam <server> <tag>: users, groups, policies created on that site
  printf '%s' "$POL" > $F/pol.json
  fadm $1 policy-add pol-$2 /chk/feat_out/site/pol.json >/dev/null
  fadm $1 user-add user-$2 secret-$2-12345 pol-$2 >/dev/null
  fadm $1 group-add grp-$2 user-$2 readonly >/dev/null
}
site_dump() { # site_dump <server> <label>
  fadm $1 user-ls > $F/$2.users.json 2>&1; fadm $1 policy-ls > $F/$2.policies.json 2>&1; fadm $1 group-ls > $F/$2.groups.json 2>&1
}

site_run() { # site_run <label> <kind1> <kind2> <tar1> <tar2>
  local label="$1"
  load_tar "$4" $V1; load_tar "$5" $V2
  local T=t; case $label in g1|g2) T=u;; esac   # same names in every run (g1/g2 start from a volume that already has the t* ones)
  srv "$3" $S2 $V2 || return 1
  srv "$2" $S1 $V1 || { stop $S2 site_${label}_2; return 1; }
  fadm $S1 sr-info > $F/$label.srinfo1.json 2>&1
  fadm $S2 sr-info > $F/$label.srinfo2.json 2>&1
  py features/site.py record http://$S1:9000 http://$S2:9000 /chk/feat_out/site/$label.start.json
  site_dump $S1 $label.start1; site_dump $S2 $label.start2
  # changes on S1, then on S2
  site_iam $S1 ${T}1
  py features/site.py ops http://$S1:9000 http://$S2:9000 ${T}1
  site_iam $S2 ${T}2
  py features/site.py ops http://$S2:9000 http://$S1:9000 ${T}2
  sleep 75   # the heal routine (leader only, siteHealTimeInterval 30s) applies the ILM expiry rules: wait for two rounds
  py features/site.py record http://$S1:9000 http://$S2:9000 /chk/feat_out/site/$label.json
  site_dump $S1 $label.end1; site_dump $S2 $label.end2
  fadm $S1 sr-status > $F/$label.srstatus1.json 2>&1
  fadm $S2 sr-status > $F/$label.srstatus2.json 2>&1
  stop $S1 site_${label}_1; stop $S2 site_${label}_2
  export_vol $V1 "$F/${label}_1.tar"; export_vol $V2 "$F/${label}_2.tar"
  rmvols $V1 $V2
}

for ph in $PHASES; do
  case $ph in
  gen)
    newvol $V1; newvol $V2
    srv go $S2 $V2 || exit 1
    srv go $S1 $V1 || exit 1
    py features/site.py seed http://$S1:9000
    site_iam $S1 pre
    fadm $S1 sr-add site1 http://$S1:9000 site2 http://$S2:9000 | tee $F/gen.sradd.json
    sleep 25
    fadm $S1 sr-info > $F/gen.srinfo1.json 2>&1
    py features/site.py record http://$S1:9000 http://$S2:9000 /chk/feat_out/site/gen.json
    site_dump $S1 gen1; site_dump $S2 gen2
    stop $S1 site_gen_1; stop $S2 site_gen_2
    export_vol $V1 $F/gen_1.tar; export_vol $V2 $F/gen_2.tar; rmvols $V1 $V2 ;;
  go)  site_run go go go $F/gen_1.tar $F/gen_2.tar ;;
  r1)  site_run r1 rust go $F/gen_1.tar $F/gen_2.tar ;;
  r2)  site_run r2 go rust $F/gen_1.tar $F/gen_2.tar ;;
  g1)  site_run g1 go go $F/r1_1.tar $F/r1_2.tar ;;
  g2)  site_run g2 go go $F/r2_1.tar $F/r2_2.tar ;;
  peermeta) # every SRBucketMeta type applied straight through peer/bucket-meta on a plain server: Go vs Rust
    for kind in go rust; do
      newvol $V1; srv $kind $S1 $V1 || exit 1
      py features/site.py peermeta http://$S1:9000 /chk/feat_out/site/peermeta.$kind.json
      stop $S1 site_peermeta_$kind; rmvols $V1
    done
    diffrec site peermeta.go peermeta.rust ;;
  diff) diffrec site go r1; diffrec site go r2 ;;
  esac
done
