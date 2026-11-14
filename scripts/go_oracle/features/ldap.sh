# LDAP identity (sourced by features_suite.sh): OpenLDAP container + ldap_identity on the server, STS AssumeRoleWithLDAPIdentity.
G=s3lite-feat-ldapsrv LD=s3lite-feat-ldap GV=s3lite-feat-ldap-gv
BASE=dc=example,dc=org
LDAPCFG="identity_ldap server_addr=$LD:389 server_insecure=on lookup_bind_dn=cn=admin,$BASE lookup_bind_password=adminpw user_dn_search_base_dn=ou=people,$BASE user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=ou=groups,$BASE group_search_filter=\"(&(objectclass=groupOfNames)(member=%d))\""

ldap_up() {
  docker inspect $LD >/dev/null 2>&1 && return 0
  docker run -d --name $LD --network $NET -e LDAP_ORGANISATION=Feat -e LDAP_DOMAIN=example.org -e LDAP_ADMIN_PASSWORD=adminpw \
    -v "$(p scripts/go_oracle/features/ldap/seed.ldif):/seed.ldif:ro" osixia/openldap:1.5.0 >/dev/null
  local i; for i in $(seq 1 60); do
    docker exec $LD ldapsearch -x -H ldap://localhost -b $BASE -D cn=admin,$BASE -w adminpw -s base dn >/dev/null 2>&1 && break; sleep 2; done
  docker exec $LD ldapadd -x -H ldap://localhost -D cn=admin,$BASE -w adminpw -f /seed.ldif | tail -3
}
ldap_down() { docker rm -f $LD >/dev/null 2>&1; }

ldap_run() { # ldap_run <label> <go|rust> <tar>
  local label="$1" kind="$2"
  load_tar "$3" $GV
  srv "$kind" $G $GV || return 1
  py features/ldap.py sts http://$G:9000 /chk/feat_out/ldap/$label.sts.json
  py features/ldap.py use http://$G:9000 /chk/feat_out/ldap/$label.sts.creds.json /chk/feat_out/ldap/$label.use.json
  py features/ldap.py use http://$G:9000 /chk/feat_out/ldap/gen.sts.creds.json /chk/feat_out/ldap/$label.use_gen_creds.json
  fadm $G ldap-entities > $F/$label.entities.json 2>&1
  fadm $G idp-ls ldap > $F/$label.idpls.json 2>&1
  fadm $G cfg-get identity_ldap > $F/$label.cfg.json 2>&1
  local ak sk tok
  read -r ak sk tok < <(python3 -c "import json,sys;c=json.load(open('$F/$label.sts.creds.json'))['alice'];sys.stdout.write(' '.join([c['AccessKeyId'],c['SecretAccessKey'],c['SessionToken']])+chr(10))")
  tok=${tok//[^A-Za-z0-9._-]/}
  FEAT_AK=$ak FEAT_SK=$sk FEAT_TOKEN=$tok fadm $G sa-add > $F/$label.sa_by_alice.json 2>&1
  fadm $G sa-ldap-add alice > $F/$label.sa_ldap_add.json 2>&1
  fadm $G sa-ls "uid=alice,ou=people,$BASE" > $F/$label.sa_ls.json 2>&1
  fadm $G ldap-keys "uid=alice,ou=people,$BASE" > $F/$label.ldap_keys.json 2>&1
  stop $G ldap_$label
  export_vol $GV "$F/${label}_g.tar"; rmvols $GV
}

for ph in $PHASES; do
  case $ph in
  gen)
    ldap_up
    newvol $GV
    srv go $G $GV || exit 1
    py features/ldap.py setup http://$G:9000
    fadm $G cfg-set "$LDAPCFG" | tee $F/gen.cfgset.json
    stop $G ldap_gen0
    srv go $G $GV || exit 1
    fadm $G policy-add ldap-ro /py/features/ldap/ldap-ro.json
    fadm $G ldap-attach readonly user "uid=alice,ou=people,$BASE"
    fadm $G ldap-attach readwrite group "cn=devs,ou=groups,$BASE"
    fadm $G ldap-attach ldap-ro user "uid=carol,ou=people,$BASE"
    py features/ldap.py sts http://$G:9000 /chk/feat_out/ldap/gen.sts.json
    py features/ldap.py use http://$G:9000 /chk/feat_out/ldap/gen.sts.creds.json /chk/feat_out/ldap/gen.use.json
    fadm $G ldap-entities > $F/gen.entities.json 2>&1
    stop $G ldap_gen
    export_vol $GV $F/gen_g.tar; rmvols $GV ;;
  go)     ldap_run go go $F/gen_g.tar ;;
  rust)   ldap_run rust rust $F/gen_g.tar ;;
  gorust) ldap_run gorust go $F/rust_g.tar ;;
  clean)  ldap_down ;;
  diff)   diffrec ldap go rust; diffrec ldap go gorust ;;
  esac
done
