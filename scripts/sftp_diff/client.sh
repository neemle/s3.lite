#!/usr/bin/env bash
# Runs inside the client container (silo-dev: OpenSSH 9.x, python3).
#   client.sh <label> <host> <sftp-port> <s3-port> <user> <auth> <batchfile> [extra ssh -o options...]
# <auth> is "pass:<password>" or "key:<identity file>" (a certificate next to it as <file>-cert.pub is used automatically).
# Prints the sftp batch transcript with timestamps / host noise normalized, then a dump of the object store.
set -uo pipefail
label=$1 host=$2 port=$3 s3port=$4 user=$5 auth=$6 batch=$7; shift 7
W=/tmp/w-$label; rm -rf $W; mkdir -p $W/dl; cd $W
python3 /sd/genfiles.py
cp /work/* .
opts=(-o BatchMode=no -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=20 -P "$port")
case "$auth" in
  pass:*)
    printf '#!/bin/sh\necho "%s"\n' "${auth#pass:}" > askpass.sh; chmod +x askpass.sh
    export SSH_ASKPASS=$W/askpass.sh SSH_ASKPASS_REQUIRE=force DISPLAY=none
    opts+=(-o PreferredAuthentications=password -o PubkeyAuthentication=no -o NumberOfPasswordPrompts=1) ;;
  key:*)
    opts+=(-i "${auth#key:}" -o IdentitiesOnly=yes -o PreferredAuthentications=publickey -o PasswordAuthentication=no) ;;
esac
timeout 120 sftp "${opts[@]}" "$@" -b "$batch" "$user@$host" 2>&1 \
  | sed -E 's/[A-Z][a-z]{2} +[0-9]{1,2} +[0-9]{2}:[0-9]{2}/<date>/; s/[A-Z][a-z]{2} +[0-9]{1,2} +[0-9]{4}/<date>/; s/[0-9]+ *\/ *[0-9]+/N/' \
  | tr '\r' '\n' | grep -v '^$' | grep -vE '^ *[0-9.]+[KMG]?B? +[0-9.]+[KMG]?B/s|100%|^Fetching|^Uploading' | sed -E 's/ +$//'
echo "rc=${PIPESTATUS[0]}"
for f in dl/*; do [ -e "$f" ] && echo "downloaded $f $(wc -c < "$f") $(sha256sum "$f" | cut -c1-12)"; done
