#!/bin/sh
# mc admin/user/policy scenarios (scenario 6). Runs in an silo-dev container (alpine cannot run the glibc mc build) with the mc binary at /mcbin/mc (see run.sh admin).
# The mc client has no image any more: build it with `go install` of its Go module into a directory and pass that directory as SMOKE_MC.
PASS=0; FAIL=0
MC=/mcbin/mc
ok() { echo "PASS $1"; PASS=$((PASS+1)); }
bad() { echo "FAIL $1 :: $2"; FAIL=$((FAIL+1)); }
t() { n="$1"; shift; if o=$("$@" 2>&1); then ok "$n"; else bad "$n" "$(echo "$o" | tail -3 | tr '\n' ' ')"; fi; }
tf() { n="$1"; shift; if o=$("$@" 2>&1); then bad "$n" "unexpectedly succeeded: $o"; else ok "$n"; fi; }
export MC_CONFIG_DIR=/tmp/mc
t alias-set $MC alias set s "$EP" "$AK" "$SK"
t admin-info $MC admin info s
$MC admin info s --json 2>&1 | head -c 600; echo
t mb $MC mb s/mcb
echo hello > /tmp/h.txt
t cp-put $MC cp /tmp/h.txt s/mcb/h.txt
t cat $MC cat s/mcb/h.txt
t ls $MC ls s/mcb
t stat $MC stat s/mcb/h.txt
t version-enable $MC version enable s/mcb
t tag-set $MC tag set s/mcb/h.txt "k1=v1&k2=v2"
t anonymous-set $MC anonymous set download s/mcb
t user-add $MC admin user add s alice alicesecret123
t user-list sh -c "$MC admin user list s | grep -q alice"
t policy-attach-readonly $MC admin policy attach s readonly --user alice
t policy-list sh -c "$MC admin policy list s | grep -q readwrite"
cat > /tmp/pol.json <<'JSON'
{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::mcb","arn:aws:s3:::mcb/*"]}]}
JSON
t policy-create $MC admin policy create s mcread /tmp/pol.json
t policy-info $MC admin policy info s mcread
t user-add-bob $MC admin user add s bob bobsecret1234
t policy-attach-custom $MC admin policy attach s mcread --user bob
$MC alias set alice "$EP" alice alicesecret123 >/dev/null 2>&1
$MC alias set bob "$EP" bob bobsecret1234 >/dev/null 2>&1
t alice-can-read $MC cat alice/mcb/h.txt
tf alice-cannot-write $MC cp /tmp/h.txt alice/mcb/x.txt
t bob-can-list $MC ls bob/mcb
tf bob-cannot-delete $MC rm bob/mcb/h.txt
t svcacct-add $MC admin user svcacct add s alice --access-key svcalice1 --secret-key svcalicesecret1
t svcacct-list $MC admin user svcacct list s alice
t group-add $MC admin group add s grp1 alice
t group-info $MC admin group info s grp1
t user-disable $MC admin user disable s bob
tf bob-disabled-denied $MC ls bob/mcb
t user-enable $MC admin user enable s bob
t user-remove $MC admin user remove s bob
t config-get $MC admin config get s api
t config-set $MC admin config set s api requests_max=0
t bucket-quota $MC quota set s/mcb --size 1GiB
tf admin-heal-unsupported-on-single-drive $MC admin heal s/mcb
t admin-scanner-status sh -c "$MC admin scanner status s | head -3"
t admin-trace-1s sh -c "timeout 3 $MC admin trace s --call s3 >/dev/null; true"
t mc-mirror sh -c "mkdir -p /tmp/m && echo x > /tmp/m/a && $MC mirror /tmp/m s/mcb/mirror"
t mc-find sh -c "$MC find s/mcb --name '*.txt' | grep -q h.txt"
t mc-du $MC du s/mcb
t mc-rm-recursive $MC rm --recursive --force --versions s/mcb
t mc-rb $MC rb s/mcb
echo "SUMMARY pass=$PASS fail=$FAIL"
[ $FAIL = 0 ]
