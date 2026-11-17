# scenario functions (sourced by scripts/sftp_diff.sh); each runs against one server kind and prints a transcript.
SFTP_BASE=(--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519)

# probe <kind> <user> <auth> <script>: the raw SFTP client (examples/sftp_probe.rs) runs a script from /sd
probe() {
  local kind=$1 user=$2 auth=$3 script=$4
  "${CLIENT[@]}" bash -c "python3 /sd/genfiles.py; /cargo-target/${S3LITE_TARGET_SUBDIR:+$S3LITE_TARGET_SUBDIR/}debug/examples/sftp_probe s3lite-sftp-$kind:8022 '$user' '$auth' /sd/$script"
}

scenario_probe() {
  local kind=$1
  start_server $kind "${SFTP_BASE[@]}" || return
  probe $kind $RK pass:$RS basic.probe
  echo "--- objects"; dump $kind
}

scenario_ossh() {
  local kind=$1
  start_server $kind "${SFTP_BASE[@]}" || return
  client $kind ossh $RK pass:$RS /sd/basic.batch
  echo "--- objects"; dump $kind
}

scenario_perms() {
  local kind=$1 who
  start_server $kind "${SFTP_BASE[@]}" || return
  adm $kind mkbucket pbk; adm $kind adduser reader readerpass123 readonly; adm $kind adduser writer writerpass123 readwrite
  adm $kind svcacct writer svcw svcwsecret123
  probe $kind $RK pass:$RS perms_seed.probe
  for who in reader:readerpass123 writer:writerpass123 writer=svc:writerpass123 writer=svc:svcwsecret123 svcw=svc:svcwsecret123 svcw:svcwsecret123 reader:wrong nobody:x reader=ldap:readerpass123; do
    echo "=== $who"; probe $kind "${who%%:*}" "pass:${who#*:}" perms.probe
  done
  echo "--- objects"; dump $kind
}

scenario_cert() {
  local kind=$1 ca a
  for ca in ed25519 ecdsa rsa; do
    echo "##### trusted CA: $ca"
    start_server $kind "${SFTP_BASE[@]}" --sftp=trusted-user-ca-key=/keys/ca_$ca.pub --sftp=disable-password-auth=true || return
    adm $kind adduser alice alicepass123 readwrite; adm $kind mkbucket cbk
    for a in pass:alicepass123 key:/keys/user_ed25519 key:/keys/user_ed25519,cert:/keys/user_ed25519-cert.pub \
        key:/keys/user_ed25519,cert:/keys/user_ed25519-ecdsa-ca-cert.pub key:/keys/user_ed25519,cert:/keys/user_ed25519-rsa-ca-cert.pub \
        key:/keys/user_ed25519,cert:/keys/user_ed25519-expired-cert.pub key:/keys/user_ed25519,cert:/keys/user_ed25519-carol-cert.pub; do
      echo "=== alice $a"; probe $kind alice "$a" cert.probe
    done
    echo "=== bob (no such user)"; probe $kind bob key:/keys/user_ed25519,cert:/keys/user_ed25519-cert.pub cert.probe
    docker rm -f s3lite-sftp-$kind >/dev/null 2>&1
  done
  echo "##### no CA, password auth enabled, key auth"
  start_server $kind "${SFTP_BASE[@]}" || return
  adm $kind adduser alice alicepass123 readwrite
  probe $kind alice key:/keys/user_ed25519 cert.probe
  probe $kind alice pass:alicepass123 cert.probe
}

scenario_algos() {
  local kind=$1 o h kv
  start_server $kind "${SFTP_BASE[@]}" --sftp=kex-algos=diffie-hellman-group14-sha256,ecdh-sha2-nistp256 \
      --sftp=cipher-algos=aes256-ctr,aes128-gcm@openssh.com --sftp=mac-algos=hmac-sha2-256,hmac-sha2-512-etm@openssh.com || return
  for o in "" "KexAlgorithms=diffie-hellman-group14-sha256" "KexAlgorithms=ecdh-sha2-nistp256" "KexAlgorithms=curve25519-sha256" \
      "Ciphers=aes256-ctr" "Ciphers=chacha20-poly1305@openssh.com" "Ciphers=aes128-gcm@openssh.com" "Ciphers=aes256-ctr MACs=hmac-sha2-256" \
      "Ciphers=aes256-ctr MACs=hmac-sha2-512-etm@openssh.com" "Ciphers=aes256-ctr MACs=hmac-sha1"; do
    echo "=== ssh options: ${o:-<default>}"
    local args=(); for kv in $o; do args+=(-o "$kv"); done
    client $kind algos $RK pass:$RS /sd/algos.batch "${args[@]}"
  done
  docker rm -f s3lite-sftp-$kind >/dev/null 2>&1
  for h in host_rsa host_ecdsa; do
    echo "##### host key $h"
    start_server $kind --sftp=address=:8022 --sftp=ssh-private-key=/keys/$h || return
    client $kind hostkey $RK pass:$RS /sd/algos.batch
    docker rm -f s3lite-sftp-$kind >/dev/null 2>&1
  done
}

scenario_startup() {
  local kind=$1 args
  for args in "" "--sftp=ssh-private-key=/keys/host_ed25519" "--sftp=address=:8022" "--sftp=address=:8022 --sftp=ssh-private-key=/nonexistent" \
      "--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519.pub" "--sftp=foo" "--sftp=address=nonsense --sftp=ssh-private-key=/keys/host_ed25519" \
      "--sftp=address=:99999 --sftp=ssh-private-key=/keys/host_ed25519" "--sftp=address=:0 --sftp=ssh-private-key=/keys/host_ed25519" \
      "--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519 --sftp=kex-algos=bogus" \
      "--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519 --sftp=cipher-algos=" \
      "--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519 --sftp=trusted-user-ca-key=/nonexistent" \
      "--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519 --sftp=trusted-user-ca-key=/keys/host_ed25519" \
      "--sftp=address=:9000 --sftp=ssh-private-key=/keys/host_ed25519" \
      "--sftp=address=:8022 --sftp=ssh-private-key=/keys/host_ed25519 --sftp=mystery=1"; do
    echo "=== $args"
    docker rm -f s3lite-sftp-$kind >/dev/null 2>&1
    if [ "$kind" = go ]; then
      docker run --name s3lite-sftp-$kind --network $NET -e MINIO_ROOT_USER=$RK -e MINIO_ROOT_PASSWORD=$RS -v "$KEYS:/keys:ro" -v "$(p .check/go_bin):/bin/gobin:ro" \
        alpine timeout 12 /bin/gobin/silo-go server /data --address :9000 $args > "$OUT/startup.$kind.tmp" 2>&1
    else
      docker run --name s3lite-sftp-$kind --network $NET -e MINIO_ROOT_USER=$RK -e MINIO_ROOT_PASSWORD=$RS -v "$KEYS:/keys:ro" -v "$TARGET_VOL:/cargo-target:ro" \
        -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- ${S3LITE_DEV_IMAGE:-silo-dev} timeout 12 /cargo-target/${S3LITE_TARGET_SUBDIR:+$S3LITE_TARGET_SUBDIR/}debug/s3lite server /data --address :9000 $args > "$OUT/startup.$kind.tmp" 2>&1
    fi
    rc=$?; case $rc in 0|124|143) echo "exit=running (stopped by timeout)";; *) echo "exit=$rc";; esac; grep -E "FATAL|ERROR|SFTP Server listening" "$OUT/startup.$kind.tmp" | sed -E 's/^[0-9T:.Z-]+ //' | head -6
  done
}

# LDAP: an openldap container (osixia/openldap, already present) with two users; sftp logins `user`, `user=ldap`
LDAPDN="dc=example,dc=org"
start_ldap() {
  docker rm -f s3lite-sftp-ldap >/dev/null 2>&1
  docker run -d --name s3lite-sftp-ldap --network $NET -e LDAP_ORGANISATION=Example -e LDAP_DOMAIN=example.org -e LDAP_ADMIN_PASSWORD=admin \
    -e LDAP_TLS=false osixia/openldap:1.5.0 --loglevel info >/dev/null
  local i
  for i in $(seq 1 60); do
    docker exec s3lite-sftp-ldap ldapsearch -x -H ldap://localhost -b $LDAPDN -D cn=admin,$LDAPDN -w admin >/dev/null 2>&1 && break
    sleep 1
  done
  docker exec -i s3lite-sftp-ldap ldapadd -x -H ldap://localhost -D cn=admin,$LDAPDN -w admin >/dev/null <<LDIF
dn: ou=people,$LDAPDN
objectClass: organizationalUnit
ou: people

dn: ou=groups,$LDAPDN
objectClass: organizationalUnit
ou: groups

dn: uid=lalice,ou=people,$LDAPDN
objectClass: inetOrgPerson
cn: lalice
sn: Alice
uid: lalice
userPassword: ldappass1

dn: uid=lnopol,ou=people,$LDAPDN
objectClass: inetOrgPerson
cn: lnopol
sn: Nopol
uid: lnopol
userPassword: ldappass2
LDIF
}

scenario_ldap() {
  local kind=$1 who
  start_ldap
  SRV_ENV=(-e MINIO_IDENTITY_LDAP_SERVER_ADDR=s3lite-sftp-ldap:389 -e MINIO_IDENTITY_LDAP_SERVER_INSECURE=on
    -e MINIO_IDENTITY_LDAP_LOOKUP_BIND_DN=cn=admin,$LDAPDN -e MINIO_IDENTITY_LDAP_LOOKUP_BIND_PASSWORD=admin
    -e MINIO_IDENTITY_LDAP_USER_DN_SEARCH_BASE_DN=ou=people,$LDAPDN "-e" "MINIO_IDENTITY_LDAP_USER_DN_SEARCH_FILTER=(uid=%s)"
    -e MINIO_IDENTITY_LDAP_GROUP_SEARCH_BASE_DN=ou=groups,$LDAPDN "-e" "MINIO_IDENTITY_LDAP_GROUP_SEARCH_FILTER=(&(objectClass=groupOfNames)(member=%d))")
  start_server $kind "${SFTP_BASE[@]}" || { SRV_ENV=(); return; }
  adm $kind mkbucket lbk; adm $kind adduser reader readerpass123 readonly
  adm $kind ldappolicy uid=lalice,ou=people,$LDAPDN readwrite
  for who in lalice:ldappass1 lalice=ldap:ldappass1 lalice:wrong lnopol:ldappass2 lnopol=ldap:ldappass2 reader:readerpass123 reader=ldap:readerpass123 reader=svc:readerpass123 nobody=ldap:x; do
    echo "=== $who"; probe $kind "${who%%:*}" "pass:${who#*:}" ldap.probe
  done
  echo "--- objects"; dump $kind
  SRV_ENV=()
  docker rm -f s3lite-sftp-ldap >/dev/null 2>&1
}

# a 100 MiB upload and download through one session (timing goes to $OUT/large.<kind>.time, not into the transcript)
scenario_large() {
  local kind=$1 t0
  start_server $kind "${SFTP_BASE[@]}" || return
  t0=$(date +%s)
  "${CLIENT[@]}" bash -c "HUGE=1 python3 /sd/genfiles.py; PROBE_TIMES=1 /cargo-target/${S3LITE_TARGET_SUBDIR:+$S3LITE_TARGET_SUBDIR/}debug/examples/sftp_probe s3lite-sftp-$kind:8022 $RK pass:$RS /sd/large.probe" 2> "$OUT/large.$kind.time"
  echo "elapsed $(( $(date +%s) - t0 ))s" >> "$OUT/large.$kind.time"
}

# 250 objects in one listing (READDIR pages of 100 entries) and an upload cut off in the middle (nothing may be stored)
scenario_many() {
  local kind=$1 i
  start_server $kind "${SFTP_BASE[@]}" || return
  "${CLIENT[@]}" bash -c "{ echo 'mkdir /many'; for i in \$(seq -w 1 250); do echo \"put /work/small.txt /many/f\$i.txt\"; done;     echo 'ls /many'; echo 'ls /many/'; } > /tmp/many.probe; python3 /sd/genfiles.py;     /cargo-target/${S3LITE_TARGET_SUBDIR:+$S3LITE_TARGET_SUBDIR/}debug/examples/sftp_probe s3lite-sftp-$kind:8022 $RK pass:$RS /tmp/many.probe"
  probe $kind $RK pass:$RS partial.probe
  sleep 2
  echo "--- objects"; dump $kind
}

# 100 MiB through the OpenSSH client (64 pipelined requests): timing only, in $OUT/large_ossh.<kind>.time
scenario_large_ossh() {
  local kind=$1 t0 t1
  start_server $kind "${SFTP_BASE[@]}" || return
  printf -- '-mkdir /bigo\n-mkdir /bigo/d\n' > "$OUT/bigo.batch1"
  t0=$(date +%s)
  "${CLIENT[@]}" bash -c "export HUGE=1; printf -- '-mkdir /bigo\n-mkdir /bigo/d\n-put huge.bin /bigo/d/\n' > /tmp/b1; \
    bash /sd/client.sh lo s3lite-sftp-$kind 8022 9000 $RK pass:$RS /tmp/b1" 2>&1 | tail -3
  t1=$(date +%s); echo "put elapsed $((t1 - t0))s" > "$OUT/large_ossh.$kind.time"
  "${CLIENT[@]}" bash -c "export HUGE=1; printf -- '-get /bigo/d/huge.bin/huge.bin dl/huge.bin\n' > /tmp/b2; \
    bash /sd/client.sh lo2 s3lite-sftp-$kind 8022 9000 $RK pass:$RS /tmp/b2" 2>&1 | tail -3
  echo "get elapsed $(( $(date +%s) - t1 ))s" >> "$OUT/large_ossh.$kind.time"
}
