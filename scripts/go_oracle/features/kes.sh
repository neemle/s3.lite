# KES (sourced by features_suite.sh): quay.io/minio/kes server (fs keystore, TLS, client identity) + SSE-KMS through it.
G=s3lite-feat-kessrv K=s3lite-feat-kes GV=s3lite-feat-kes-gv CV=s3lite-feat-kes-certs KV=s3lite-feat-kes-keys
KESIMG=quay.io/minio/kes:latest
KESENV=(-e MINIO_KMS_KES_ENDPOINT=https://$K:7373 -e MINIO_KMS_KES_CERT_FILE=/kc/client.crt -e MINIO_KMS_KES_KEY_FILE=/kc/client.key
        -e MINIO_KMS_KES_KEY_NAME=feat-default -e MINIO_KMS_KES_CAPATH=/kc/server.crt -v $CV:/kc:ro)

kes_up() {
  docker rm -f $K >/dev/null 2>&1; rmvols $CV $KV
  docker volume create $CV >/dev/null; docker volume create $KV >/dev/null
  docker run --rm -v $CV:/c --entrypoint /kes $KESIMG identity new --key /c/server.key --cert /c/server.crt --dns $K --ip 127.0.0.1 $K >/dev/null 2>&1 \
    || docker run --rm -v $CV:/c $KESIMG identity new --key /c/server.key --cert /c/server.crt --dns $K --ip 127.0.0.1 $K
  docker run --rm -v $CV:/c $KESIMG identity new --key /c/client.key --cert /c/client.crt feat-client
  local id; id=$(docker run --rm -v $CV:/c $KESIMG identity of /c/client.crt | tail -1)
  docker run --rm -i -v $CV:/c alpine sh -c "cat > /c/config.yml" <<CFG
address: 0.0.0.0:7373
admin:
  identity: disabled
tls:
  key: /c/server.key
  cert: /c/server.crt
policy:
  s3lite:
    allow:
      - /v1/key/create/*
      - /v1/key/generate/*
      - /v1/key/decrypt/*
      - /v1/key/encrypt/*
      - /v1/key/delete/*
      - /v1/key/list/*
      - /v1/key/describe/*
      - /v1/status
      - /v1/metrics
      - /v1/api
      - /v1/log/error
      - /v1/log/audit
    identities:
      - $id
keystore:
  fs:
    path: /keys
CFG
  docker run -d --name $K --network $NET -v $CV:/c:ro -v $KV:/keys $KESIMG server --config /c/config.yml --auth=off >/dev/null
  sleep 3; docker logs $K 2>&1 | tail -5
}
kes_down() { docker rm -f $K >/dev/null 2>&1; rmvols $CV $KV; }

kes_run() { # kes_run <label> <go|rust> <tar> <mutate>
  local label="$1" kind="$2" mut="$4"
  load_tar "$3" $GV
  NO_STATIC_KMS=1 srv "$kind" $G $GV "${KESENV[@]}" || return 1
  fadm $G kms-status > $F/$label.kmsstatus.json 2>&1
  fadm $G kms-keys > $F/$label.kmskeys.json 2>&1
  py features/kes.py check http://$G:9000 /chk/feat_out/kes/$label.json $mut
  stop $G kes_$label
  export_vol $GV "$F/${label}_g.tar"; rmvols $GV
}

for ph in $PHASES; do
  case $ph in
  gen)
    kes_up; newvol $GV
    NO_STATIC_KMS=1 srv go $G $GV "${KESENV[@]}" || exit 1
    fadm $G kms-create feat-key2; fadm $G kms-create feat-key3
    fadm $G kms-status > $F/gen.kmsstatus.json 2>&1; cat $F/gen.kmsstatus.json
    py features/kes.py gen http://$G:9000
    stop $G kes_gen; export_vol $GV $F/gen_g.tar; rmvols $GV ;;
  go)     kes_run go go $F/gen_g.tar 1 ;;
  rust)   kes_run rust rust $F/gen_g.tar 1 ;;
  gorust) kes_run gorust go $F/rust_g.tar 0 ;;
  clean)  kes_down ;;
  diff)   diffrec kes go rust; diffrec kes go gorust ;;
  esac
done
