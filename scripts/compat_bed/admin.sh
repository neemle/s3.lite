# Users, groups, policies, service accounts, quota, stored configuration, a remote tier and a replication target, through
# either admin API: the original one (driven by its command line client, ADMIN_MODE=client) or this server's REST
# (/api/v1, ADMIN_MODE=rest). admin_dump answers in one shape for both, so two observations can be compared.
# Sourced after client.sh and server.sh; $ENDPOINT is the server.

# the configuration keys the dump compares; storage_class exists only on an erasure set
declare -A CONFIG_KEYS=([scanner]="speed alert_excess_versions" [api]="stale_uploads_expiry" [storage_class]="rrs")

subsystems() { echo scanner api; [ "$DRIVE_COUNT" -le 1 ] || echo storage_class; }

policy_of() {
  jq -cn --arg actions "$1" --arg resource "$2" \
    '{Version: "2012-10-17", Statement: [{Effect: "Allow", Action: ($actions / ","), Resource: [$resource]}]}'
}

# --- the original admin client ------------------------------------------------------------------------------------------

# client_run <arguments...>: the JSON lines of the client as a list; fails with what the client said
client_run() {
  local work code=0 lines said
  work=$(mktemp -d)
  timeout "${ADMIN_TIMEOUT:-60}" "$ADMIN_CLIENT" --insecure --json "$@" </dev/null >"$work/out" 2>"$work/err" || code=$?
  # documents, one after another or printed over several lines; else the lines that are JSON among other text
  # callers run this inside a condition: what may not fail says so itself
  lines=$(jq -cs . "$work/out" 2>/dev/null) || lines=$(jq -cR 'fromjson?' "$work/out" | jq -cs .) || return 1
  said=$(jq -r 'map(select(type == "object" and .status == "error")) | .[0] // empty
    | "\(.error.message): \(.error.cause.message)"' <<<"$lines") || return 1
  if [ -z "$said" ] && [ "$code" != 0 ]; then
    said="client exit $code: $(head -c 200 "$([ -s "$work/err" ] && echo "$work/err" || echo "$work/out")")"
  fi
  discard "$work"
  [ -z "$said" ] || { echo "$said" >&2; return 1; }
  printf '%s\n' "$lines"
}
client_alias() { client_run alias set "${1:-s}" "${2:-$ENDPOINT}" "$ROOT_USER" "$ROOT_PASSWORD" >/dev/null; }

# --- this server's REST -----------------------------------------------------------------------------------------------

# rest <method> <path> [body]: prints the answer; fails with status and text for 300 and above
rest() {
  local method=$1 path=$2 work status hash
  work=$(mktemp -d)
  printf '%s' "${3:-}" >"$work/in"
  hash=$(sha256sum <"$work/in" | cut -c1-64)
  local send=()
  case $method in PUT | POST) send=(--data-binary "@$work/in" -H 'Content-Type:') ;; esac
  status=$(curl -sk --max-time 90 -X "$method" --aws-sigv4 aws:amz:us-east-1:s3 --user "$ROOT" \
    -H "x-amz-content-sha256: $hash" "${send[@]}" -o "$work/out" -w '%{http_code}' "${REST_ENDPOINT:-$ENDPOINT}/api/v1$path") ||
    { discard "$work"; echo "$method $path: no answer" >&2; return 1; }
  if [ "$status" -ge 300 ]; then
    echo "  $method $path: HTTP $status $(head -c 1500 "$work/out")" >&2
    echo "$method $path: HTTP $status $(head -c 200 "$work/out")" >&2
    discard "$work"
    return 1
  fi
  cat "$work/out"
  discard "$work"
}

# --- the operations -----------------------------------------------------------------------------------------------------

admin_user_add() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest PUT "/users/$1" "$(jq -cn --arg secretKey "$2" '{$secretKey, status: "enabled"}')"
  else client_run admin user add s "$1" "$2"; fi
}
# admin_user_status <name> <on|off>
admin_user_status() {
  local word=disable status=disabled
  [ "$2" != on ] || { word=enable status=enabled; }
  if [ "$ADMIN_MODE" = rest ]; then rest PUT "/users/$1/status?status=$status"; else client_run admin user "$word" s "$1"; fi
}
admin_user_remove() {
  if [ "$ADMIN_MODE" = rest ]; then rest DELETE "/users/$1"; else client_run admin user remove s "$1"; fi
}
admin_policy_set() {
  if [ "$ADMIN_MODE" = rest ]; then rest PUT "/policies/$1" "$2"; return; fi
  printf '%s' "$2" >"/tmp/policy-$1.json"
  client_run admin policy create s "$1" "/tmp/policy-$1.json"
}
# admin_attach <policy> <user|group> <name>
admin_attach() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest POST /policy-mappings/attach "$(jq -cn --arg policy "$1" --arg kind "$2" --arg name "$3" '{policies: [$policy], ($kind): $name}')"
  else client_run admin policy attach s "$1" "--$2" "$3"; fi
}
group_body() { jq -cn --arg group "$1" --arg member "$2" --argjson isRemove "$3" '{$group, members: [$member], $isRemove}'; }
admin_group_add() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest PUT "/groups/$1/members" "$(group_body "$1" "$2" false)"
  else client_run admin group add s "$1" "$2"; fi
}
admin_group_status() {
  local word=disable status=disabled
  [ "$2" != on ] || { word=enable status=enabled; }
  if [ "$ADMIN_MODE" = rest ]; then rest PUT "/groups/$1/status?status=$status"; else client_run admin group "$word" s "$1"; fi
}
# admin_svc_add <parent> <access key> <secret> <policy or empty>
admin_svc_add() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest PUT /service-accounts "$(jq -cn --arg targetUser "$1" --arg accessKey "$2" --arg secretKey "$3" --arg policy "${4:-}" \
      '{$targetUser, $accessKey, $secretKey} + (if $policy == "" then {} else {policy: ($policy | fromjson)} end)')"
    return
  fi
  local extra=()
  if [ -n "${4:-}" ]; then
    printf '%s' "$4" >/tmp/svc-policy.json
    extra=(--policy /tmp/svc-policy.json)
  fi
  client_run admin user svcacct add s "$1" --access-key "$2" --secret-key "$3" "${extra[@]}"
}
admin_svc_remove() {
  if [ "$ADMIN_MODE" = rest ]; then rest DELETE "/service-accounts/$1"; else client_run admin user svcacct rm s "$1"; fi
}
admin_quota_set() {
  if [ "$ADMIN_MODE" = rest ]; then rest PUT "/buckets/$1/quota" "{\"quota\":$2,\"size\":$2,\"quotatype\":\"hard\"}"
  else client_run quota set "s/$1" --size "$2"; fi
}
# admin_config_set <subsystem> <key=value>...
admin_config_set() {
  if [ "$ADMIN_MODE" = rest ]; then rest PUT /config/kv "$*"; else client_run admin config set s "$@"; fi
}
# admin_tier_add <name> <endpoint> <access> <secret> <bucket>
admin_tier_add() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest PUT /tiers "$(jq -cn --arg Name "$1" --arg Endpoint "$2" --arg AccessKey "$3" --arg SecretKey "$4" --arg Bucket "$5" \
      '{Version: "v1", Type: "s3", $Name, S3: {$Name, $Endpoint, $AccessKey, $SecretKey, $Bucket, Region: "us-east-1"}}')"
  else
    client_run ilm tier add s3 s "$1" --endpoint "$2" --access-key "$3" --secret-key "$4" --bucket "$5" --region us-east-1
  fi
}
admin_tier_edit() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest POST "/tiers/$1" "$(jq -cn --arg access "$2" --arg secret "$3" '{$access, $secret}')"
  else client_run ilm tier update s "$1" --access-key "$2" --secret-key "$3"; fi
}
# admin_replication_add <bucket> <host> <access> <secret> <target bucket>
admin_replication_add() {
  if [ "$ADMIN_MODE" != rest ]; then
    client_run replicate add "s/$1" --remote-bucket "https://$3:$4@$2/$5" --priority 1
    return
  fi
  local arn answer
  arn=$(rest PUT "/buckets/$1/replication-targets" "$(jq -cn --arg sourcebucket "$1" --arg endpoint "$2" --arg accessKey "$3" \
    --arg secretKey "$4" --arg targetbucket "$5" '{$sourcebucket, $endpoint, credentials: {$accessKey, $secretKey},
      $targetbucket, secure: true, type: "replication", path: "auto", api: "s3v4"}')") || return
  answer=$(api "$ENDPOINT" "$ROOT" s3api put-bucket-replication --bucket "$1" --replication-configuration "$(jq -c \
    '{Role: "", Rules: [{ID: "r1", Status: "Enabled", Priority: 1, Filter: {Prefix: ""},
      DeleteMarkerReplication: {Status: "Enabled"}, Destination: {Bucket: .}}]}' <<<"$arn")") || return
  local said
  said=$(error_of "$answer") || return
  [ "$said" = ok ] || { echo "$said" >&2; return 1; }
}

# --- the dump ---------------------------------------------------------------------------------------------------------

# only "not there" has to compare equal across the two adapters
DUMP_JQ='
  def names: (. // "") | split(",") | map(select(. != "")) | sort;
  def as_list: if type == "array" then sort else [.] end;
  def policy: [(. // {}).Statement[]? | [.Effect, (.Action // [] | as_list), (.Resource // [] | as_list)]] | sort;'

failure() {
  local said=${1//[$'\t\n']/ }
  case $said in
    *"does not exist"* | *"not found"*) echo '"not found"' ;;
    *) jq -cn --arg said "error: ${said:0:200}" '$said' ;;
  esac
}

# entry <jq filter> <command...>: the filtered answer of the command, or its failure in one shape; no answer is a failure
entry() {
  local filter=$1 work out= code=0 said
  shift
  work=$(mktemp -d)
  "$@" >"$work/out" 2>"$work/err" || code=$?
  if [ "$code" = 0 ]; then
    out=$(jq -cs "$DUMP_JQ if length == 0 then error(\"no answer\") else . end | $filter" "$work/out" 2>>"$work/err") || out=
  fi
  if [ -n "$out" ]; then
    printf '%s\n' "$out"
  else
    said=$(tail -n 1 "$work/err")
    failure "$said"
  fi
  discard "$work"
}

# object <file of names> <jq filter> <command...>: {name: entry}; the command gets each name as its last argument
object() {
  local list=$1 filter=$2 name names value
  shift 2
  [ -s "$list" ] || { echo '{}'; return 0; }
  names=$(sort -u "$list")
  while IFS= read -r name; do
    value=$(entry "$filter" "$@" "$name" </dev/null)
    jq -cn --arg key "$name" --argjson value "$value" '{$key, $value}'
  done <<<"$names" | jq -cs from_entries
}

config_get_rest() {
  rest GET "/config/kv?key=$1" | jq -R -s --arg keys "${CONFIG_KEYS[$1]}" '
    [splits("\\s+") | select(contains("=")) | split("=") | {key: .[0], value: (.[1:] | join("="))}] | from_entries as $kv
    | reduce ($keys | split(" "))[] as $k ({}; .[$k] = ($kv[$k] // "" | sub("^\"+"; "") | sub("\"+$"; "")))'
}

admin_dump() {
  local sub config=() work value one set
  if [ "$ADMIN_MODE" = client ]; then
    # one probe first: without it a server whose IAM never loads costs a timeout per question
    work=$(ADMIN_TIMEOUT=30 client_run admin user list s 2>&1) || {
      jq -cn --arg unavailable "${work:0:200}" '{$unavailable}'
      return
    }
    local users user group policy svc quota tiers
    users=$(entry '.[0] | map(select(has("accessKey")) | {key: .accessKey, value: null}) | from_entries' client_run admin user list s)
    user=$(object "$CTX/users" '.[0][0] | [.userStatus, (.policyName | names)]' client_run admin user info s)
    group=$(object "$CTX/groups" '.[0][0] | [.groupStatus, (.members // [] | sort), (.groupPolicy | names)]' client_run admin group info s)
    policy=$(object "$CTX/policies" '.[0][0].policyInfo.Policy | if . == null then error("no policy") else policy end' client_run admin policy info s)
    svc=$(object "$CTX/svcs" '.[0][0] | [.parentUser, .accountStatus]' client_run admin user svcacct info s)
    quota=$(object "$CTX/quotas" '.[0][0].quota' quota_info)
    for sub in $(subsystems); do
      value=$(entry "(.[0][0].config // [] | map(.kv // []) | add // []
        | map({key, value}) | from_entries) as \$kv
        | reduce (\"${CONFIG_KEYS[$sub]}\" / \" \")[] as \$k ({}; .[\$k] = \$kv[\$k])" client_run admin config get s "$sub")
      one=$(jq -cn --arg key "$sub" --argjson value "$value" '{$key, $value}')
      config+=("$one")
    done
    tiers=$(entry '.[0][0].tiers // [] | map(.Name) | sort' client_run ilm tier ls s)
  else
    local users user group policy svc quota tiers
    users=$(entry '.[0] | if type == "object" then keys else . end | map({key: ., value: null}) | from_entries' rest GET /users)
    user=$(object "$CTX/users" '.[0] | [.status, (.policyName | names)]' rest_get /users)
    group=$(object "$CTX/groups" '.[0] | [.status, (.members // [] | sort), (.policy | names)]' rest_get /groups)
    policy=$(object "$CTX/policies" '.[0] | policy' rest_get /policies)
    svc=$(object "$CTX/svcs" '.[0] | [.parentUser, .accountStatus]' rest_get /service-accounts)
    quota=$(object "$CTX/quotas" '.[0].quota' rest_quota)
    for sub in $(subsystems); do
      value=$(entry '.[0]' config_get_rest "$sub")
      one=$(jq -cn --arg key "$sub" --argjson value "$value" '{$key, $value}')
      config+=("$one")
    done
    tiers=$(entry '.[0] // [] | map(.S3.Name // .Name // "") | sort' rest GET /tiers)
  fi
  set=$(printf '%s\n' "${config[@]}" | jq -cs from_entries)
  jq -cn --argjson users "$users" --argjson user "$user" --argjson group "$group" --argjson policy "$policy" \
    --argjson svc "$svc" --argjson quota "$quota" --argjson config "$set" \
    --argjson tiers "$tiers" '{$users, $user, $group, $policy, $svc, $quota, $config, $tiers}'
}

rest_get() { rest GET "$1/$(url_value "$2")"; }
rest_quota() { rest GET "/buckets/$1/quota"; }
quota_info() { client_run quota info "s/$1"; }
