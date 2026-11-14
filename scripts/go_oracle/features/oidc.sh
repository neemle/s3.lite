# OpenID identity (sourced by features_suite.sh): mock issuer (python, container s3lite-feat-oidc), identity_openid on the server,
# STS AssumeRoleWithWebIdentity with policy claim.
G=s3lite-feat-oidcsrv M=s3lite-feat-oidc GV=s3lite-feat-oidc-gv
OIDCCFG="identity_openid config_url=http://$M:8080/.well-known/openid-configuration client_id=feat-client client_secret=feat-secret claim_name=policy claim_prefix= display_name=FeatIdP scopes=openid"

oidc_up() {
  docker container inspect $M >/dev/null 2>&1 && return 0
  docker image inspect s3lite-feat-oidc >/dev/null 2>&1 || docker build -q -t s3lite-feat-oidc - >/dev/null <<DF
FROM s3lite-oracle-py
RUN pip install --no-cache-dir pyjwt cryptography
DF
  mkdir -p $F
  docker run -d --name $M --network $NET -e OIDC_ALG=${OIDC_ALG:-RS256} -v "$(p scripts/go_oracle):/py:ro" -v "$(p .check):/chk" s3lite-feat-oidc python -u /py/features/oidc_mock.py /chk/feat_out/oidc/key${OIDC_ALG:+.$OIDC_ALG}.pem 8080 >/dev/null
  sleep 3
}
oidc_down() { docker rm -f $M >/dev/null 2>&1; }

oidc_run() { # oidc_run <label> <go|rust> <tar>
  local label="$1" kind="$2"
  load_tar "$3" $GV
  srv "$kind" $G $GV || return 1
  py features/oidc.py sts http://$G:9000 /chk/feat_out/oidc/$label.sts.json
  py features/oidc.py use http://$G:9000 /chk/feat_out/oidc/$label.sts.creds.json /chk/feat_out/oidc/$label.use.json
  py features/oidc.py use http://$G:9000 /chk/feat_out/oidc/gen.sts.creds.json /chk/feat_out/oidc/$label.use_gen_creds.json
  fadm $G idp-ls openid > $F/$label.idpls.json 2>&1
  fadm $G cfg-get identity_openid > $F/$label.cfg.json 2>&1
  stop $G oidc_$label
  export_vol $GV "$F/${label}_g.tar"; rmvols $GV
}

for ph in $PHASES; do
  case $ph in
  gen)
    oidc_up; newvol $GV
    srv go $G $GV || exit 1
    py features/oidc.py setup http://$G:9000
    fadm $G cfg-set "$OIDCCFG" | tee $F/gen.cfgset.json
    stop $G oidc_gen0
    srv go $G $GV || exit 1
    py features/oidc.py sts http://$G:9000 /chk/feat_out/oidc/gen.sts.json
    py features/oidc.py use http://$G:9000 /chk/feat_out/oidc/gen.sts.creds.json /chk/feat_out/oidc/gen.use.json
    stop $G oidc_gen; export_vol $GV $F/gen_g.tar; rmvols $GV ;;
  go)     oidc_run go go $F/gen_g.tar ;;
  rust)   oidc_run rust rust $F/gen_g.tar ;;
  gorust) oidc_run gorust go $F/rust_g.tar ;;
  clean)  oidc_down ;;
  diff)   diffrec oidc go rust; diffrec oidc go gorust ;;
  esac
done
