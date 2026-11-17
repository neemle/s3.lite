#!/usr/bin/env bash
# Mixed Go/Rust cluster smoke test (DOS-83): Go nodes (the oracle binary) and Rust nodes serve ONE distributed erasure set.
#   scripts/mixed_cluster_smoke.sh [--kinds go,rust] [--drives 2] [--capture] [--keep] [--log-dir DIR] [--phases a,b,...]
# kinds   one entry per node, in node order: go|rust (node1 = first entry). Default go,rust (2 nodes); 4 nodes: go,rust,go,rust
# --tls-ca     like --tls, but the node certificate is issued by a CA (a separate self-signed certificate that is the
#               only entry of certs/CAs), the way an operator with a private CA runs it
# --tls        https between all nodes and for every client: a self-signed cert (SAN node1..node8) in the volume
#               s3lite-mixed-tls-certs, also installed as CA, so the grid websocket (wss), peer REST, storage REST and lock REST all run over TLS
# STAGGER=<s>   start the nodes in reverse order, <s> seconds apart (peers boot late)
# phases  default: up,cross,heal,kill-rust,restart-rust,rollback,reverse  (see run_phase below)
#           up            start all nodes, wait for the S3 API of each
#           cross         PUT / multipart / versions / delete through every node, GET + list through every node
#           admin         admin info through every node (ServerInfo over the grid); IAM users/policies/service accounts and
#                         config written through one node must be visible through all others (peer REST over the grid)
#           heal          admin heal (deep) through the first Go node and the first Rust node
#           kill-rust     docker kill every Rust node; the Go nodes must still read everything; PUT must fail
#           restart-rust  start the killed Rust nodes again as Rust: rejoin, write, read
#           rollback      stop all Rust nodes and start them as Go on the same drives: everything readable, writes work
#           bootstrap-reject  negative check, run it with RUST_EXTRA_ENV= (empty) and --kinds go,rust,rust,rust: without the declared
#                         Go checksum a Go node whose peers are all Rust never verifies them (waits forever, S3 not served) and
#                         every node logs the binary checksum mismatch; the phase only starts the nodes and inspects the logs
#           reverse       replace the Go nodes by Rust nodes one by one (rolling migration to Rust): reads/writes after each step
#           tls-wrong-ca, tls-wrong-trust, tls-expired, tls-san, tls-plain, tls-rotate   (need --tls, use --drives 1 and 4 nodes)
#                         TLS negative cases, see the block above tls_negative: one node ($NEG_NODE, default the last) is broken, the
#                         cluster is observed (signature lines in tlsneg.sig: S3 status + admin info peers per node, log texts), the node is
#                         fixed and the cluster must recover. Run each phase with go,go,go,go / rust,rust,rust,rust / go,rust,go,rust and
#                         diff the tlsneg.sig files (kind names removed): the three clusters must fail the same way.
# Needs: docker; the Go oracle binary .check/go_bin/silo-go (scripts/go_oracle); the Rust debug binary in the build volume
# (SILO_TARGET_VOL, default silo-target-mixed: scripts/dk.sh cargo build); image s3lite-grid-boto3 (built here if missing).
# Containers, network and volumes are named s3lite-mixed-* (MIXED_PREFIX=<name> replaces the prefix) and are removed at the end (unless --keep).
set -u
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
KINDS="go,rust"; DRIVES=2; CAPTURE=0; KEEP=0; TLS=0; TLS_CA=0; PHASES="up,cross,admin,heal,kill-rust,restart-rust,rollback,reverse"
LOGDIR=".check/mixed_docker/logs/run-$(date +%Y%m%d-%H%M%S)"
while [ $# -gt 0 ]; do
  case "$1" in
    --kinds) KINDS="$2"; shift 2;; --drives) DRIVES="$2"; shift 2;; --capture) CAPTURE=1; shift;; --keep) KEEP=1; shift;; --tls) TLS=1; shift;; --tls-ca) TLS=1; TLS_CA=1; shift;;
    --log-dir) LOGDIR="$2"; shift 2;; --phases) PHASES="$2"; shift 2;; *) echo "unknown option $1"; exit 2;;
  esac
done
IFS=, read -r -a KIND <<< "$KINDS"      # KIND[0] = node1
N=${#KIND[@]}
PFX="${MIXED_PREFIX:-s3lite-mixed}"   # MIXED_PREFIX=<name>: own container/network/volume names (parallel runs)
NET=$PFX-net
BIN_VOL="${SILO_TARGET_VOL:-silo-target-mixed}"
RUST_BIN=/cargo-target/debug/s3lite
W="$PWD"; if command -v cygpath >/dev/null 2>&1; then W="$(cygpath -w "$PWD")"; fi
GOBIN_DIR="${GOBIN_DIR:-$W/.check/go_bin}"   # GOBIN_DIR=<docker volume> (with silo-go, oracle-admin) avoids reading the binary through a bind mount
PYIMG=s3lite-grid-boto3
ROOT_USER=minioadmin; ROOT_PASS=minioadmin
SCHEME=http; TLS_ARGS=""; TLS_MOUNT=""; TLS_VOL=$PFX-tls-certs
if [ "$TLS" = 1 ]; then SCHEME=https; TLS_ARGS="--certs-dir /certs"; TLS_MOUNT="-v $TLS_VOL:/certs:ro"; fi
ENDPOINTS="$SCHEME://node{1...$N}/data{1...$DRIVES}"
# Rust bootstrap policy for mixed clusters: the operator declares the MD5 of the Go binary (see src/cmd/bootstrap_peer_server.rs)
GO_MD5="$(md5sum .check/go_bin/silo-go | cut -d' ' -f1)"
RUST_EXTRA_ENV="${RUST_EXTRA_ENV--e S3LITE_BOOTSTRAP_GO_CHECKSUM=$GO_MD5}"
GO_EXTRA_ENV="${GO_EXTRA_ENV-}"
mkdir -p "$LOGDIR"
LOGFILE="$LOGDIR/run.log"
PASS=0; FAIL=0
say() { echo "=== $(date +%H:%M:%S) $*" | tee -a "$LOGFILE"; }
ok() { PASS=$((PASS+1)); echo "  ok   $*" | tee -a "$LOGFILE"; }
bad() { FAIL=$((FAIL+1)); echo "  FAIL $*" | tee -a "$LOGFILE"; }
node_name() { echo "$PFX-node$1"; }
vol_name() { echo "$PFX-vol-n$1-d$2"; }

cleanup() {
  for i in $(seq 1 "$N"); do docker rm -f "$(node_name "$i")" >/dev/null 2>&1; done
  docker rm -f $PFX-tcpdump >/dev/null 2>&1
  [ "$TLS" = 1 ] && docker volume rm "$TLS_VOL" >/dev/null 2>&1
  docker network rm "$NET" >/dev/null 2>&1
  docker volume rm "$CA_VOL" >/dev/null 2>&1
  for i in $(seq 1 "$N"); do docker volume rm "$PFX-tls-n$i" >/dev/null 2>&1; done
  for i in $(seq 1 "$N"); do for d in $(seq 1 "$DRIVES"); do docker volume rm "$(vol_name "$i" "$d")" >/dev/null 2>&1; done; done
}

start_node() { # start_node <idx> <kind>
  local i="$1" kind="$2" mounts="" d eps="$ENDPOINTS" targs="$TLS_ARGS" tmount
  tmount="$(tls_mount "$i")"
  if [ "$i" = "$PLAIN_NODE" ]; then eps="http://node{1...$N}/data{1...$DRIVES}"; targs=""; tmount=""; fi
  for d in $(seq 1 "$DRIVES"); do mounts="$mounts -v $(vol_name "$i" "$d"):/data$d"; done
  docker rm -f "$(node_name "$i")" >/dev/null 2>&1
  if [ "$kind" = go ]; then
    docker run -d --name "$(node_name "$i")" --hostname "node$i" --network "$NET" --network-alias "node$i" \
      -v "$GOBIN_DIR:/bin/gobin:ro" $tmount $mounts -e MINIO_ROOT_USER=$ROOT_USER -e MINIO_ROOT_PASSWORD=$ROOT_PASS $GO_EXTRA_ENV \
      alpine /bin/gobin/silo-go server "$eps" --address :9000 --console-address :9001 $targs >/dev/null
  else
    docker run -d --name "$(node_name "$i")" --hostname "node$i" --network "$NET" --network-alias "node$i" \
      -v "$BIN_VOL:/cargo-target:ro" $tmount $mounts -e MINIO_ROOT_USER=$ROOT_USER -e MINIO_ROOT_PASSWORD=$ROOT_PASS \
      -e RUST_BACKTRACE=1 $RUST_EXTRA_ENV ${RUST_NODE_ENV:-} \
      -e S3LITE_SYS_DIR=.minio.sys -e S3LITE_INTERNAL_META_PREFIX=x-minio-internal- "${S3LITE_DEV_IMAGE:-silo-dev}" "$RUST_BIN" server "$eps" --address :9000 --console-address :9001 $targs >/dev/null
  fi
  KIND[$((i-1))]="$kind"
}

py() { docker run --rm --network "$NET" -e SMOKE_INSECURE="$TLS" -v "$W\\scripts:/s:ro" $PYIMG python /s/mixed_cluster_smoke.py "$@" 2>&1 | tee -a "$LOGFILE"; return "${PIPESTATUS[0]}"; }
# check <description> <client args...>: runs the python client, counts ok / fail
chk() { local what="$1"; shift; if py "$@" >/dev/null; then ok "$what"; else bad "$what"; py "$@" | tail -5; fi; }
ep() { echo "$SCHEME://node$1:9000"; }
snap_logs() { local i; for i in $(seq 1 "$N"); do docker logs "$(node_name "$i")" > "$LOGDIR/node$i.${KIND[$((i-1))]}.$1.log" 2>&1; done; }
indices_of() { local i; for i in $(seq 1 "$N"); do [ "${KIND[$((i-1))]}" = "$1" ] && echo "$i"; done; }
first_of() { indices_of "$1" | head -1; }
# liveness: the node process is running
alive() { [ "$(docker inspect -f '{{.State.Running}}' "$(node_name "$1")" 2>/dev/null)" = true ]; }
ALL_TAGS=""
add_tag() { if [ -z "$ALL_TAGS" ]; then ALL_TAGS="$1"; else ALL_TAGS="$ALL_TAGS,$1"; fi; }

wait_ready() { # wait for S3 on node $1 (up to ~3 min)
  if py ready "$(ep "$1")" >/dev/null; then ok "node$1 (${KIND[$(($1-1))]}) S3 API ready"; else bad "node$1 (${KIND[$(($1-1))]}) S3 API never became ready"; snap_logs notready; return 1; fi
}

# read everything written so far through the given nodes
verify_via() { # verify_via <desc> <idx...>
  local desc="$1" i; shift
  for i in "$@"; do
    chk "$desc: verify all objects through node$i (${KIND[$((i-1))]})" verify "$(ep "$i")" "$ALL_TAGS"
    chk "$desc: listings through node$i (${KIND[$((i-1))]})" list "$(ep "$i")" "$ALL_TAGS"
  done
}

phase_up() {
  say "network + $N nodes ($KINDS), $DRIVES drives each: $ENDPOINTS"
  docker network create "$NET" >/dev/null || { bad "network"; return 1; }
  if [ "$CAPTURE" = 1 ]; then
    mkdir -p .check/mixed_docker/pcap
  fi
  local i
  if [ -n "${STAGGER:-}" ]; then
    # STAGGER=<seconds>: start the nodes in REVERSE order with that delay in between (a node must wait for peers that are
    # not up yet, never exit: regression for the lossy offline-drives error that made a Rust node die with FATAL)
    for i in $(seq "$N" -1 1); do start_node "$i" "${KIND[$((i-1))]}"; sleep "$STAGGER"; done
  else
  # the first node is started first so a capture sidecar can join its network namespace before anything talks
  for i in $(seq 1 "$N"); do
    start_node "$i" "${KIND[$((i-1))]}"
    if [ "$i" = 1 ] && [ "$CAPTURE" = 1 ]; then
      docker run -d --name $PFX-tcpdump --network "container:$(node_name 1)" --cap-add NET_ADMIN --cap-add NET_RAW \
        -v "$W\\.check\\mixed_docker\\pcap:/pcap" alpine sh -c \
        "apk add --no-cache tcpdump >/dev/null 2>&1 && tcpdump -i any -s 0 -U -w /pcap/${PCAP_NAME:-capture}.pcap tcp port 9000" >/dev/null
      sleep 6
    fi
  done
  fi
  for i in $(seq 1 "$N"); do wait_ready "$i" || return 1; done
  snap_logs up
}

phase_cross() {
  say "cross: write through every node, read and list through every node"
  local i
  for i in $(seq 1 "$N"); do
    chk "write through node$i (${KIND[$((i-1))]})" write "$(ep "$i")" "w$i"
    add_tag "w$i"
    verify_via "after write w$i" $(seq 1 "$N")
  done
  local first="" s
  for i in $(seq 1 "$N"); do
    s=$(py snapshot "$(ep "$i")" "$ALL_TAGS" | grep SNAPSHOT | tr -d '\r')
    if [ -z "$first" ]; then first="$s"; fi
    if [ -n "$s" ] && [ "$s" = "$first" ]; then ok "listing digest identical on node$i ($s)"; else bad "listing digest differs on node$i: '$s' vs '$first'"; fi
  done
  snap_logs cross
}

admin_cli() { # admin_cli <idx> [args...]  (admin_types client built from go-src: .check/go_bin/oracle-admin)
  local i="$1"; shift
  docker run --rm --network "$NET" -v "$GOBIN_DIR:/b:ro" alpine /b/oracle-admin "$SCHEME://node$i:9000" $ROOT_USER $ROOT_PASS "$@"
}

phase_admin() {
  say "admin: admin info, IAM + config written through one node, read through the others"
  local i w
  for i in $(seq 1 "$N"); do
    chk "admin info through node$i (${KIND[$((i-1))]}): $N servers online, $((N*DRIVES)) drives ok" admininfo "$(ep "$i")" "$N" "$((N*DRIVES))"
  done
  chk "bucket plain" mkbucket "$(ep 1)" plain
  w=1
  if admin_cli "$w" > "$LOGDIR/admin.write.node$w.txt" 2>&1; then ok "admin writes (users, group, policies, service accounts, config) through node$w (${KIND[$((w-1))]})"; else bad "admin writes through node$w: $(tail -2 "$LOGDIR/admin.write.node$w.txt" | tr '
' ' ')"; fi
  local ref=""
  for i in $(seq 1 "$N"); do
    admin_cli "$i" dump 2>"$LOGDIR/admin.dump.node$i.err" | python -c "
import json,sys
t=sys.stdin.read(); d=json.loads(t[t.index('{'):])
d.pop('policy_names',None)   # built-in canned policy set belongs to the binary, not to the cluster state
def norm(x):                  # Go keeps policy Action/Resource sets in maps: their JSON order differs per node and reload
    if isinstance(x,dict):
        for k in list(x):
            if k in ('Action','NotAction','Resource','NotResource') and isinstance(x[k],list): x[k]=sorted(x[k])
            else: x[k]=norm(x[k])
    elif isinstance(x,list): x=[norm(v) for v in x]
    elif isinstance(x,str) and x.startswith('{'):
        try: x=norm(json.loads(x))
        except ValueError: pass
    return x
d=norm(d)
print(json.dumps(d,sort_keys=True,indent=1))" > "$LOGDIR/admin.dump.node$i.json" 2>>"$LOGDIR/admin.dump.node$i.err"
    if [ -s "$LOGDIR/admin.dump.node$i.json" ] && grep -q oracleuser "$LOGDIR/admin.dump.node$i.json"; then
      if [ -z "$ref" ]; then ref="$LOGDIR/admin.dump.node$i.json"; ok "admin dump through node$i (${KIND[$((i-1))]}) shows the users written through node$w"
      elif cmp -s "$ref" "$LOGDIR/admin.dump.node$i.json"; then ok "admin dump through node$i (${KIND[$((i-1))]}) identical to the first"
      else bad "admin dump through node$i differs: $(diff "$ref" "$LOGDIR/admin.dump.node$i.json" | head -5 | tr '
' ' ')"; fi
    else bad "admin dump through node$i (${KIND[$((i-1))]}) empty or without the users: $(head -c 300 "$LOGDIR/admin.dump.node$i.err")"; fi
  done
  snap_logs admin
}

phase_heal() {
  say "heal: admin heal through the first Go and the first Rust node"
  local k i
  for k in go rust; do
    i=$(first_of "$k"); [ -z "$i" ] && continue
    if docker run --rm --network "$NET" -v "$GOBIN_DIR:/b:ro" alpine /b/oracle-admin "$SCHEME://node$i:9000" $ROOT_USER $ROOT_PASS heal > "$LOGDIR/heal.node$i.$k.txt" 2>&1; then
      ok "admin heal via node$i ($k): $(tail -1 "$LOGDIR/heal.node$i.$k.txt" | tr -d '\r' | cut -c1-120)"
    else
      bad "admin heal via node$i ($k): $(tail -2 "$LOGDIR/heal.node$i.$k.txt" | tr -d '\r' | tr '\n' ' ' | cut -c1-200)"
    fi
  done
  verify_via "after heal" $(seq 1 "$N")
}

phase_kill_rust() {
  say "kill-rust: docker kill every Rust node; read through the Go nodes"
  local i g
  for i in $(indices_of rust); do docker kill "$(node_name "$i")" >/dev/null; done
  sleep 3
  for g in $(indices_of go); do
    verify_via "rust nodes dead" "$g"
  done
  g=$(first_of go)
  chk "PUT fails through node$g without quorum" putfail "$(ep "$g")" mixbkt during-outage 2048
  snap_logs kill-rust
}

phase_restart_rust() {
  say "restart-rust: killed Rust nodes come back as Rust"
  local i
  for i in $(indices_of rust); do start_node "$i" rust; done
  for i in $(indices_of rust); do wait_ready "$i" || return 1; done
  # quorum returns: write through a Rust node and through a Go node
  local r g; r=$(first_of rust); g=$(first_of go)
  chk "write through node$r (rust) after restart" write "$(ep "$r")" "r$r"; add_tag "r$r"
  chk "write through node$g (go) after restart" write "$(ep "$g")" "g$g"; add_tag "g$g"
  verify_via "after rust restart" $(seq 1 "$N")
  snap_logs restart-rust
}

phase_rollback() {
  say "rollback: replace every Rust node by the Go binary on the same drives"
  local i
  for i in $(indices_of rust); do docker stop -t 30 "$(node_name "$i")" >/dev/null; done
  for i in $(indices_of rust); do start_node "$i" go; done
  for i in $(seq 1 "$N"); do wait_ready "$i" || return 1; done
  verify_via "pure Go after rollback" $(seq 1 "$N")
  chk "write through node1 on the pure Go cluster" write "$(ep 1)" "rb1"; add_tag rb1
  verify_via "pure Go after write" $(seq 1 "$N")
  snap_logs rollback
}

phase_reverse() {
  say "reverse: rolling migration, replace Go nodes by Rust nodes one by one"
  local i
  for i in $(seq 1 "$N"); do
    if [ "${KIND[$((i-1))]}" = go ]; then
      docker stop -t 30 "$(node_name "$i")" >/dev/null
      start_node "$i" rust
      wait_ready "$i" || return 1
      verify_via "migration step node$i -> rust" $(seq 1 "$N")
      chk "write through node$i after switching it to rust" write "$(ep "$i")" "m$i"; add_tag "m$i"
    fi
  done
  verify_via "pure Rust cluster" $(seq 1 "$N")
  snap_logs reverse
}

phase_bootstrap_reject() {
  say "bootstrap-reject: no S3LITE_BOOTSTRAP_GO_CHECKSUM, Go node1 with Rust-only peers"
  docker network create "$NET" >/dev/null || { bad "network"; return 1; }
  local i
  for i in $(seq 1 "$N"); do start_node "$i" "${KIND[$((i-1))]}"; done
  sleep 60
  snap_logs bootstrap-reject
  local g; g=$(first_of go)
  if grep -qE "Expected [^ ]+ binary checksum" "$LOGDIR/node$g.go.bootstrap-reject.log"; then ok "Go node$g rejects its Rust peers: $(grep -m1 -oE 'Expected [^ ]+ binary checksum[^]]*' "$LOGDIR/node$g.go.bootstrap-reject.log" | cut -c1-110)"; else bad "Go node$g did not report a checksum mismatch"; fi
  if grep -q "Waiting for at least" "$LOGDIR/node$g.go.bootstrap-reject.log"; then ok "Go node$g keeps waiting for a valid peer (does not serve)"; else bad "Go node$g does not wait for peers"; fi
  if py ready "$(ep "$g")" 3 >/dev/null 2>&1; then bad "Go node$g serves S3 although all its peers have another binary"; else ok "Go node$g does not serve S3"; fi
  local r; r=$(first_of rust)
  if grep -qE "Expected [^ ]+ binary checksum" "$LOGDIR/node$r.rust.bootstrap-reject.log"; then ok "Rust node$r rejects the Go peer: $(grep -m1 -oE 'Expected [^ ]+ binary checksum[^)]*' "$LOGDIR/node$r.rust.bootstrap-reject.log" | cut -c1-110)"; else bad "Rust node$r did not report a checksum mismatch"; fi
}

# ---- TLS negative cases (needs --tls): one node of the cluster has a broken TLS setup ----
# tls-wrong-ca     the node has a certificate of ANOTHER CA and trusts only that CA (an isolated PKI)
# tls-wrong-trust  the node trusts only another CA (its own certificate is fine: only its outgoing connections fail)
# tls-expired      the node serves an expired certificate
# tls-san          the node serves a valid certificate that does not name it (SAN mismatch)
# tls-plain        the node runs plain HTTP (http:// endpoints, no certs dir) among TLS nodes
# tls-rotate       certificate rotation on a running cluster: new certificate + SIGHUP, expired + timed reload, fixed + SIGHUP
# NEG_NODE=<i> picks the broken node (default: the last one). Each phase builds its own cluster (own per-node cert volumes
# $PFX-tls-nN, one CA volume $PFX-tls-ca) and writes one signature line per node and step to $LOGDIR/tlsneg.sig: the Go-only,
# Rust-only and mixed runs must produce the same signatures. The signature of a node is what a client sees through it.
NEG_NODE="${NEG_NODE:-$N}"; CA_VOL=$PFX-tls-ca; OSSL=s3lite-openssl; PERNODE=0; PLAIN_NODE=0
SAN_ALL="DNS:localhost,DNS:node1,DNS:node2,DNS:node3,DNS:node4,DNS:node5,DNS:node6,DNS:node7,DNS:node8,IP:127.0.0.1"
VALID="-days 3650"; EXPIRED="-not_before 20200101000000Z -not_after 20200102000000Z"
tls_mount() { if [ "$PERNODE" = 1 ]; then echo "-v $PFX-tls-n$1:/certs:ro"; else echo "$TLS_MOUNT"; fi; }
other_than() { local i; for i in $(seq 1 "$N"); do [ "$i" != "$1" ] && { echo "$i"; return; }; done; }
note() { echo "  --   $*" | tee -a "$LOGFILE"; }
pyca() { docker run --rm --network "$NET" -e SMOKE_CA=/ca/ca1.crt -v "$CA_VOL:/ca:ro" -v "$W\scripts:/s:ro" $PYIMG python /s/mixed_cluster_smoke.py "$@" 2>&1; }

node_certs() { # node_certs <idx> <issuer ca> <SAN list> <validity args> <trusted ca>: (re)writes the certificate volume of one node
  local i="$1" ca="$2" san="$3" val="$4" trust="$5"
  docker volume create "$PFX-tls-n$i" >/dev/null
  docker run --rm -v "$CA_VOL:/ca:ro" -v "$PFX-tls-n$i:/certs" $OSSL sh -c "cd /certs && mkdir -p CAs && rm -f public.crt private.key &&
    cp /ca/$trust.crt CAs/ca.crt && openssl req -new -newkey rsa:2048 -nodes -keyout private.key -out /tmp/l.csr -subj /CN=node$i 2>/dev/null &&
    printf 'subjectAltName=$san\nextendedKeyUsage=serverAuth,clientAuth\n' > /tmp/l.ext &&
    openssl x509 -req -in /tmp/l.csr -CA /ca/$ca.crt -CAkey /ca/$ca.key -CAcreateserial -CAserial /tmp/s.srl -out public.crt $val -extfile /tmp/l.ext 2>/dev/null &&
    chmod -R a+rX /certs && chmod 644 private.key" || bad "certificates of node$i"
}
neg_setup() { # two CAs (ca1 is the trusted one), healthy certificates for every node, per-node cert volumes
  docker image inspect $OSSL >/dev/null 2>&1 || printf 'FROM alpine\nRUN apk add --no-cache openssl\n' | docker build -q -t $OSSL - >/dev/null
  docker volume rm "$CA_VOL" >/dev/null 2>&1; docker volume create "$CA_VOL" >/dev/null
  docker run --rm -v "$CA_VOL:/ca" $OSSL sh -c 'cd /ca && for c in ca1 ca2; do openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -keyout $c.key -out $c.crt -subj "/CN=s3lite-test-$c" 2>/dev/null; done; chmod a+r *'
  PERNODE=1; local i
  for i in $(seq 1 "$N"); do node_certs "$i" ca1 "$SAN_ALL" "$VALID" ca1; done
}
neg_restart() { docker stop -t 30 "$(node_name "$1")" >/dev/null; start_node "$1" "${KIND[$(($1-1))]}"; }
probe_all() { # probe_all <step>: one signature line per node (strict TLS verification), plus the insecure view of the broken node
  local step="$1" i sig
  for i in $(seq 1 "$N"); do
    sig="$(pyca probe "$(ep "$i")" | tr -d '\r' | tail -1)"
    echo "$step node$i ${KIND[$((i-1))]}: $sig" | tee -a "$LOGFILE" "$LOGDIR/tlsneg.sig" >/dev/null
    echo "  sig  $step node$i (${KIND[$((i-1))]}): $sig" | tee -a "$LOGFILE"
  done
  sig="$(py probe "$(ep "$NEG_NODE")" | tr -d '\r' | tail -1)"
  echo "$step node$NEG_NODE insecure: $sig" >> "$LOGDIR/tlsneg.sig"; echo "  sig  $step node$NEG_NODE (insecure client): $sig" | tee -a "$LOGFILE"
}
tls_lines() { # tls_lines <log tag> <node idx>: TLS related log lines of a node, volatile parts removed
  grep -aiE 'x509|tls|certificate|handshake|unknown authority|alert' "$LOGDIR/node$2.${KIND[$(($2-1))]}.$1.log" \
    | sed -E 's/[0-9]{4}-[0-9]{2}-[0-9]{2}[T ][0-9:.]+Z?//g; s/\x1b\[[0-9;]*m//g; s/[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+(:[0-9]+)?/<ip>/g; s/Sleeping [0-9.]+(ms|s|m)/Sleeping <d>/; s/ +/ /g' | sort | uniq -c | sort -rn | head -12
}
neg_break() { # neg_break <case>: leaves the broken configuration of node $NEG_NODE ready for a (re)start
  local x="$NEG_NODE"
  case "$1" in
    wrong-ca) node_certs "$x" ca2 "$SAN_ALL" "$VALID" ca2;;
    wrong-trust) node_certs "$x" ca1 "$SAN_ALL" "$VALID" ca2;;
    expired) node_certs "$x" ca1 "$SAN_ALL" "$EXPIRED" ca1;;
    san) node_certs "$x" ca1 "DNS:other.example" "$VALID" ca1;;
    plain) PLAIN_NODE="$x";;
  esac
}
neg_fix() { PLAIN_NODE=0; node_certs "$NEG_NODE" ca1 "$SAN_ALL" "$VALID" ca1; }

tls_negative() { # tls_negative <case>: healthy cluster -> break one node -> observe -> fix it -> observe
  local c="$1" x="$NEG_NODE" g
  g=$(other_than "$x"); say "tls-$c: $N nodes ($KINDS), node$x (${KIND[$((x-1))]}) broken, node$g is the reference"
  neg_setup; phase_up || return 1
  chk "healthy: write through node$g" write "$(ep "$g")" "n0$c"; add_tag "n0$c"
  probe_all "$c healthy"
  neg_break "$c"; neg_restart "$x"; sleep "${NEG_WAIT:-45}"
  probe_all "$c broken"
  chk "broken: write through node$g (write quorum without node$x)" write "$(ep "$g")" "n1$c"; add_tag "n1$c"
  chk "broken: read through node$g" verify "$(ep "$g")" "$ALL_TAGS"
  snap_logs "$c-broken"; tls_lines "$c-broken" "$x" | sed 's/^/  log  broken node'"$x"': /' | tee -a "$LOGFILE"; tls_lines "$c-broken" "$g" | sed 's/^/  log  node'"$g"': /' | tee -a "$LOGFILE"
  neg_fix; neg_restart "$x"
  wait_ready "$x" || return 1
  sleep 10; probe_all "$c fixed"
  verify_via "$c fixed" $(seq 1 "$N")
  chk "$c fixed: write through node$x (${KIND[$((x-1))]})" write "$(ep "$x")" "n2$c"; add_tag "n2$c"
  verify_via "$c fixed, all objects" "$g"
  snap_logs "$c-fixed"
}

sigline() { echo "$*" >> "$LOGDIR/tlsneg.sig"; echo "  sig  $*" | tee -a "$LOGFILE"; }
cert_info() { # cert_info <idx>: serial and expiry of the certificate node <idx> serves (no verification, like openssl s_client)
  docker run --rm --network "$NET" $OSSL sh -c "echo | openssl s_client -connect node$1:9000 -servername node$1 2>/dev/null |
    openssl x509 -noout -serial -enddate 2>&1 | tr '\n' ' '" | tr -d '\r'
}
rotate_step() { # rotate_step <label> <cert|expired|untrusted> <hup|timer|restart> <expected: new|same>
  local label="$1" kind="$2" how="$3" want="$4" x="$NEG_NODE" before after got
  before=$(cert_info "$x")
  case "$kind" in
    cert) node_certs "$x" ca1 "$SAN_ALL" "$VALID" ca1;;
    expired) node_certs "$x" ca1 "$SAN_ALL" "$EXPIRED" ca1;;
    untrusted) node_certs "$x" ca2 "$SAN_ALL" "$VALID" ca1;;
  esac
  case "$how" in
    hup) docker kill -s HUP "$(node_name "$x")" >/dev/null; sleep 6;;
    timer) sleep 16;;
    restart) neg_restart "$x"; wait_ready "$x" >/dev/null;;
  esac
  after=$(cert_info "$x"); got=same; [ "$before" != "$after" ] && got=new
  sigline "rotate $label: $kind via $how: node$x serves a $got certificate"
  [ "$got" = "$want" ] && ok "rotate $label: node$x serves a $got certificate" || bad "rotate $label: node$x serves a $got certificate, expected $want"
  probe_all "rotate $label"
}
tls_rotate() { # certificate rotation on a running cluster: files replaced, then SIGHUP / the timed reload / a restart
  local x="$NEG_NODE" g; g=$(other_than "$x")
  say "tls-rotate: $N nodes ($KINDS), certificates of node$x (${KIND[$((x-1))]}) replaced while the cluster runs"
  neg_setup; phase_up || return 1
  chk "healthy: write through node$g" write "$(ep "$g")" n0rot; add_tag n0rot
  probe_all "rotate healthy"
  rotate_step "1 new certificate" cert hup new
  chk "rotated certificate: write through node$x" write "$(ep "$x")" n1rot; add_tag n1rot
  rotate_step "2 expired, no signal (timed reload)" expired timer new
  rotate_step "3 fixed again" cert hup new
  rotate_step "4 certificate of an untrusted CA" untrusted hup new
  rotate_step "5 fixed again, restart" cert restart new
  verify_via "after rotations" $(seq 1 "$N")
  chk "after rotations: write through node$x" write "$(ep "$x")" n2rot; add_tag n2rot
  snap_logs rotate
}

run_phase() { case "$1" in
  tls-wrong-ca) tls_negative wrong-ca;; tls-wrong-trust) tls_negative wrong-trust;; tls-expired) tls_negative expired;;
  tls-san) tls_negative san;; tls-plain) tls_negative plain;;
  tls-rotate) tls_rotate;;
  bootstrap-reject) phase_bootstrap_reject;;
  up) phase_up;; cross) phase_cross;; admin) phase_admin;; heal) phase_heal;; kill-rust) phase_kill_rust;; restart-rust) phase_restart_rust;;
  rollback) phase_rollback;; reverse) phase_reverse;; *) echo "unknown phase $1"; return 2;; esac; }

make_ca_certs() { # CA (CN=s3lite-test-ca) -> leaf for node1..node8 + localhost; only the CA is installed in certs/CAs
  docker run --rm -v "$TLS_VOL:/certs" alpine sh -c 'apk add -q openssl >/dev/null && cd /certs && mkdir CAs &&
    openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -keyout ca.key -out CAs/ca.crt -subj "/CN=s3lite-test-ca" 2>/dev/null &&
    printf "[req]\ndistinguished_name=dn\nprompt=no\n[dn]\nCN=node1\n" > leaf.cnf &&
    printf "subjectAltName=DNS:localhost,DNS:node1,DNS:node2,DNS:node3,DNS:node4,DNS:node5,DNS:node6,DNS:node7,DNS:node8,IP:127.0.0.1\nextendedKeyUsage=serverAuth,clientAuth\n" > leaf.ext &&
    openssl req -new -newkey rsa:2048 -nodes -keyout private.key -out leaf.csr -config leaf.cnf 2>/dev/null &&
    openssl x509 -req -in leaf.csr -CA CAs/ca.crt -CAkey ca.key -CAcreateserial -out public.crt -days 3650 -extfile leaf.ext 2>/dev/null &&
    rm -f ca.key leaf.csr leaf.cnf leaf.ext CAs/ca.srl ca.srl && chmod -R a+rX /certs && chmod 644 private.key'
}
make_certs() { # self-signed cert for node1..node8 (+ localhost), also installed as the only CA (certs/CAs) like an operator would
  docker volume rm "$TLS_VOL" >/dev/null 2>&1; docker volume create "$TLS_VOL" >/dev/null
  if [ "$TLS_CA" = 1 ]; then make_ca_certs; return; fi
  docker run --rm -v "$TLS_VOL:/certs" alpine sh -c 'apk add -q openssl >/dev/null && cd /certs && mkdir CAs &&
    printf "[req]\ndistinguished_name=dn\nx509_extensions=v3\nprompt=no\n[dn]\nCN=node1\n[v3]\nsubjectAltName=DNS:localhost,DNS:node1,DNS:node2,DNS:node3,DNS:node4,DNS:node5,DNS:node6,DNS:node7,DNS:node8,IP:127.0.0.1\n" > c.cnf &&
    openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -keyout private.key -out public.crt -config c.cnf 2>/dev/null &&
    cp public.crt CAs/ca.crt && rm c.cnf && chmod -R a+rX /certs && chmod 644 private.key'
}
docker image inspect $PYIMG >/dev/null 2>&1 || docker build -q -t $PYIMG -f .check/grid_docker/Dockerfile.boto3 .check/grid_docker >/dev/null
cleanup
[ "$TLS" = 1 ] && make_certs
IFS=, read -r -a PH <<< "$PHASES"
for p in "${PH[@]}"; do run_phase "$p" || { bad "phase $p aborted"; break; }; done
snap_logs final
[ "$CAPTURE" = 1 ] && docker stop $PFX-tcpdump >/dev/null 2>&1
say "result: $PASS ok, $FAIL FAIL (kinds $KINDS, logs in $LOGDIR)"
[ "$KEEP" = 1 ] || cleanup
[ "$FAIL" = 0 ]
