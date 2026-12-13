# Two sites in site replication: the first server sets it up, the second takes both over, reads and edits, the first takes
# both back. What each site answers about the replication has to stay the same across a takeover, the state document each
# site stores (config/site-replication/state.json) has to list both sites under their deployment ids, and the two writers'
# documents are compared. Sourced by bed.sh.

SITES=(siteA siteB)
declare -A SITE_PORTS=([siteA]=9200 [siteB]=9300) # the endpoints are stored in the state: every turn uses the same
# the second server edits twice through siteA: sync mode and bandwidth limit of the peer siteB, which each site keeps for
# itself (siteA only), and the replication of expiry rules, which every site of the setup stores
EDITED=siteB
LIMIT=2000000000

site_url() { echo "https://127.0.0.1:${SITE_PORTS[$1]}"; }

# --- the admin APIs ---------------------------------------------------------------------------------------------------

site_success() {
  local answer success
  answer=$(cat)
  success=$(jq -r '.success // false' <<<"$answer")
  [ "$success" = true ] || { echo "$1: $answer" >&2; return 1; }
}
site_add() {
  if [ "$ADMIN_MODE" = rest ]; then
    local body
    body=$(for s in "${SITES[@]}"; do
      jq -cn --arg name "$s" --arg endpoints "$(site_url "$s")" --arg accessKey "$ROOT_USER" --arg secretKey "$ROOT_PASSWORD" \
        '{$name, $endpoints, $accessKey, $secretKey}'
    done | jq -cs .)
    rest PUT /site-replication "$body" | site_success add
  else
    client_run admin replicate add "${SITES[@]}" >/dev/null
  fi
}
# site_edit <deployment id of the peer>
site_edit() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest PUT /site-replication/edit "$(jq -cn --arg deploymentID "$1" --argjson limit "$LIMIT" \
      '{$deploymentID, sync: "enable", defaultbandwidth: {bandwidthLimitPerBucket: $limit, set: true}, endpoint: ""}')" |
      site_success edit
  else
    client_run admin replicate update siteA --deployment-id "$1" --mode sync >/dev/null
    client_run admin replicate update siteA --deployment-id "$1" --bucket-bandwidth "$LIMIT" >/dev/null
  fi
}
site_replicate_expiry() {
  if [ "$ADMIN_MODE" = rest ]; then
    rest PUT '/site-replication/edit?enableILMExpiryReplication=true' '{}' | site_success edit
  else
    client_run admin replicate update siteA --enable-ilm-expiry-replication >/dev/null
  fi
}
site_info() {
  if [ "$ADMIN_MODE" = rest ]; then
    REST_ENDPOINT=$(site_url "$1") rest GET /site-replication
  else
    timeout 60 "$ADMIN_CLIENT" --insecure --json admin replicate info "$1" </dev/null |
      awk 'index($0, "{") { from = 1 } from' | jq -cn 'input'
  fi
}

# one shape of what both sites answer, for both admin APIs
answers() {
  local site info out='{}'
  for site in "${SITES[@]}"; do
    info=$(site_info "$site")
    out=$(jq -c --arg site "$site" --argjson info "$info" '.[$site] = ($info | {enabled, name, serviceAccountAccessKey,
      sites: (.sites // [] | sort_by(.name // "")
        | map({endpoint, name, deploymentID, sync, defaultbandwidth, "replicate-ilm-expiry"}))})' <<<"$out")
  done
  printf '%s\n' "$out"
}

# --- checks -----------------------------------------------------------------------------------------------------------

# expect <label> <wanted JSON> <got JSON>
expect() {
  local wanted got
  jq -cn --arg key "answer $1" --argjson value "$3" '{$key, $value}' >>"$DIR/site-report"
  wanted=$(jq -cS . <<<"$2")
  got=$(jq -cS . <<<"$3")
  # nothing wanted, from a site that is not in an answer, matches nothing
  if [ -z "$wanted" ] || [ "$wanted" = null ] || [ "$wanted" != "$got" ]; then
    printf '%s\t%s\t%s\n' "$1" "$2" "$3" >>"$DIR/site-failures"
    echo "  [site $1] FAILED: expected $2, got $3"
  fi
}
# same <label> <wanted answers> <got answers>
same() {
  local site wanted got
  for site in "${SITES[@]}"; do
    wanted=$(jq -c ".$site" <<<"$2")
    got=$(jq -c ".$site" <<<"$3")
    expect "$1, $site" "$wanted" "$got"
  done
}

iam_load_errors() {
  awk 'index($0, "unable to load the policy doc") || index($0, "Unable to initialize IAM") {
      print substr($0, 1, 300); if (++found == 3) exit }' "$1" | jq -cRn '[inputs]'
}

# site_turn <kind> <label> <function>: both sites run <kind>, the function works on its admin API, both stop
site_turn() {
  local kind=$1 label=$2 act=$3 site log pids=()
  echo "  [site $label] $kind"
  for site in "${SITES[@]}"; do
    log="$DIR/site-$label-$site-$kind.log"
    server_start "$(env_of "$kind")" "$(binary_of "$kind")" "${SITE_PORTS[$site]}" "$KMS" "$log" "${SITE_DRIVES[@]/#/$ROOT_DIR/$site/}"
    server_wait "$SERVER_PID" "${SITE_PORTS[$site]}" "$log"
    pids+=("$SERVER_PID")
  done
  ENDPOINT=$(site_url siteA)
  ADMIN_MODE=$(admin_of "$kind")
  if [ "$ADMIN_MODE" = client ]; then
    client_alias s
    for site in "${SITES[@]}"; do client_alias "$site" "$(site_url "$site")"; done
  fi
  "$act"
  for site in "${pids[@]}"; do server_stop "$site"; done
  for site in "${SITES[@]}"; do
    expect "$label $site, policies loaded by $kind" '[]' "$(iam_load_errors "$DIR/site-$label-$site-$kind.log")"
  done
}

# site_state <turn> <edited: true|false>: the stored state of each site: printed, checked, and reduced to what both writers
# must produce
site_state() {
  local turn=$1 edited=$2 site label ids='{}' names id record drives problems state text
  for site in "${SITES[@]}"; do
    id=$(jq -er .id "$ROOT_DIR/$site/d1/.minio.sys/format.json")
    ids=$(jq -c --arg site "$site" --arg id "$id" '.[$site] = $id' <<<"$ids")
  done
  names=$(jq -c 'to_entries | map({key: .value, value: "<id of \(.key)>"}) | from_entries' <<<"$ids")
  for site in "${SITES[@]}"; do
    label="$turn $site"
    drives=("${SITE_DRIVES[@]/#/$ROOT_DIR/$site/}")
    record="$DIR/state-$turn-$site.json"
    "$BED_READER" record config/site-replication/state.json "$(kms_key)" "${drives[@]}" >"$record" ||
      echo '{"error":"unreadable"}' >"$record"
    jq -r 'if . != null and .text != null then .text else tostring end' "$record" >"$record.text"
    echo "  [site $label] stored state: $(cat "$record.text")"
    state=$("$BED_DIR/judge.sh" document "$record" "$names")
    jq -cn --arg key "state $label" --argjson value "$state" '{$key, $value}' >>"$DIR/site-report"
    text=$(jq -r '. != null and .text != null' "$record")
    if [ "$text" = true ]; then
      problems=$("$BED_DIR/judge.sh" site "$record.text" "$ids" "$site" "$edited") || [ $? = 1 ]
    else
      problems=$(jq -c '["no readable state: \(tojson)"]' "$record")
    fi
    expect "stored $label" '[]' "$problems"
  done
}

site_set_up() {
  site_add
  sleep 5
  WRITTEN=$(answers)
}
site_change() {
  local now
  now=$(answers)
  same "2-takeover by $SECOND" "$WRITTEN" "$now"
  site_edit "$PEER"
  sleep 3
  site_replicate_expiry
  sleep 3
  CHANGED=$(answers)
}
site_return() {
  local now
  now=$(answers)
  same "3-handback to $FIRST" "$CHANGED" "$now"
}

# site_case: one order of the two servers over the drives of two sites
site_case() {
  local site peers
  site_turn "$FIRST" 1-add site_set_up
  peers=$(jq '.siteA.sites | length' <<<"$WRITTEN")
  [ "$peers" -gt 0 ] || { echo "$FIRST did not set up site replication: $WRITTEN" >&2; return 1; }
  site_state 1-add false
  PEER=$(jq -er '.siteA.sites[1].deploymentID' <<<"$WRITTEN") # sorted by name: siteB
  site_turn "$SECOND" 2-edit site_change
  site_state 2-edit true
  expect "2-edit applied to the peer" '"enable"' "$(jq -c '.siteA.sites[1].sync' <<<"$CHANGED")"
  for site in "${SITES[@]}"; do
    expect "2-edit applied, $site" '[true,true]' "$(jq -c ".$site.sites | map(.\"replicate-ilm-expiry\")" <<<"$CHANGED")"
  done
  site_turn "$FIRST" 3-handback site_return
  site_state 3-handback true
  jq -cs from_entries "$DIR/site-report" >"$DIR/site.json"
}
