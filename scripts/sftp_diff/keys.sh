#!/usr/bin/env bash
# generates host / user / CA keys and user certificates into /keys (idempotent)
cd /keys || exit 1
[ -f host_ed25519 ] && exit 0
ssh-keygen -q -t ed25519 -N '' -f host_ed25519
ssh-keygen -q -t rsa -b 2048 -N '' -f host_rsa
ssh-keygen -q -t ecdsa -b 256 -N '' -f host_ecdsa
ssh-keygen -q -t ed25519 -N '' -f user_ed25519
ssh-keygen -q -t ed25519 -N '' -f ca_ed25519
ssh-keygen -q -t ecdsa -b 256 -N '' -f ca_ecdsa
ssh-keygen -q -t rsa -b 2048 -N '' -f ca_rsa
# user certificates for the user key: principal alice signed by each CA, an expired one, and one for another principal
mk() { # mk <ca> <identity> <principals> <validity> <serial> <name>
  ssh-keygen -q -s "ca_$1" -I "$2" -n "$3" -V "$4" -z "$5" user_ed25519.pub && { [ "$6" = cert ] || mv user_ed25519-cert.pub "user_ed25519-$6.pub"; }
}
mk ecdsa alice-ecdsa-ca alice +1h 2 ecdsa-ca-cert
mk rsa alice-rsa-ca alice +1h 3 rsa-ca-cert
mk ed25519 expired alice 20200101:20200102 9 expired-cert
mk ed25519 carol-cert carol +1h 10 carol-cert
mk ed25519 alice-cert alice +1h 1 cert
chmod 600 host_ed25519 host_rsa host_ecdsa user_ed25519 ca_ed25519 ca_ecdsa ca_rsa
chmod 644 *.pub
