# The judgements of the compatibility bed (scripts/compat_bed/judge.sh): which differences between the two servers are
# accepted, and why. Every other difference fails the bed. Adding to a list here is a decision about compatibility, not
# about the bed.

def absent: "<absent>";

def pointer($path): if $path == "" then "/" else $path end;

# two observations: [path, left, right] where they differ; objects are compared name by name
def differences($a; $b; $path):
  if ($a | type) == "object" and ($b | type) == "object" then
    (($a | keys) + ($b | keys) | unique)[] as $k
    | if ($a | has($k)) | not then ["\($path)/\($k)", absent, $b[$k]]
      elif ($b | has($k)) | not then ["\($path)/\($k)", $a[$k], absent]
      else differences($a[$k]; $b[$k]; "\($path)/\($k)") end
  elif $a != $b then [pointer($path), $a, $b]
  else empty end;

# two drive structures: as above, and lists of objects of one length are compared item by item
def structure_differences($a; $b; $path):
  def item($o; $k): if $o | has($k) then $o[$k] else absent end;
  if ($a | type) == "object" and ($b | type) == "object" then
    (($a | keys) + ($b | keys) | unique)[] as $k
    | structure_differences(item($a; $k); item($b; $k); "\($path)/\($k)")
  elif ($a | type) == "array" and ($b | type) == "array" and ($a | length) == ($b | length) and ($a | length) > 0
    and all(($a + $b)[]; type == "object") then
    range($a | length) as $i | structure_differences($a[$i]; $b[$i]; "\($path)[\($i)]")
  elif $a != $b then [pointer($path), $a, $b]
  else empty end;

def whole($pattern): test("\\A(?:" + $pattern + ")\\z");

# --- the structural differences with a stated reason ---------------------------------------------------------------

# two lists of names that differ by exactly these (case ignored), the rest in the same order
def only($a; $b; $original; $ours):
  ($a | type) == "array" and ($b | type) == "array"
  and ([$a[] | tostring | ascii_downcase] as $la | [$b[] | tostring | ascii_downcase] as $lb
    | ([$la[] | select(IN($lb[]) | not)] | sort) == ($original | sort)
    and ([$lb[] | select(IN($la[]) | not)] | sort) == ($ours | sort)
    and [$la[] | select(IN($lb[]))] == [$lb[] | select(IN($la[]))]);

def meta($name): "x-minio-internal-" + $name;

def structure_known:
  "\\.minio\\.sys" as $sys
  | "/" + $sys as $root
  | "/xl\\.meta\\+*/versions\\[0\\]/" as $version
  | [
      {path: ($root + "/multipart/[0-9a-f]{64}/[^/]+" + $version + "MetaSys"),
       ours: [meta("multipart-v1-bucket"), meta("multipart-v1-object")],
       why: "the names of a pending upload, which a bucket-wide ListMultipartUploads needs; the original ignores the keys and they are gone from the completed object"},
      {path: ($root + "/buckets/cfg/\\.metadata\\.bin/xl\\.meta/record/msgpack/CorsConfig(XML|UpdatedAt)"),
       ours_only: true,
       why: "the data set stores a bucket CORS configuration here, which the original server does not have"},
      {path: ($root + "/buckets/cfg/\\.metadata\\.bin/xl\\.meta/record/key order"),
       ours: ["corsconfigupdatedat", "corsconfigxml"],
       why: "the same two keys"},
      {path: ("/comp/ssec\\.txt" + $version + "MetaSys"),
       original: [meta("actual-size"), meta("compression")],
       why: "SSE-C data is never compressed here: replication sends it as stored, without the compression keys"},
      {path: ("/lock/(compliance|default)" + $version + "MetaSys"),
       ours: [meta("objectlock-retention-timestamp")],
       why: "the time of a retention, which orders replicated updates of it; the original ignores the key"},
      {path: ("/lock/hold-[ab]" + $version + "MetaSys"),
       ours: [meta("objectlock-legalhold-timestamp"), meta("objectlock-retention-timestamp")],
       why: "the default retention applies beside a legal hold, and each carries its time"},
      {path: ("/lock/hold-[ab]" + $version + "MetaUsr"),
       ours: ["x-amz-object-lock-mode", "x-amz-object-lock-retain-until-date"],
       why: "a legal hold on a request does not drop the default retention of the bucket, which the original does"},
      {path: ("/repl/replicated" + $version + "MetaSys"),
       original: [meta("replication-status"), meta("replication-timestamp")],
       why: "an original server cannot be added as a replication target of this one, so nothing is replicated (DOS-308)"},
      {path: ("/repl/replicated" + $version + "MetaUsr"),
       original: ["x-amz-replication-status"],
       why: "the same: no replication target"},
      {path: ($root + "/config/iam/groups/[^/]+/members\\.json/xl\\.meta/record/json/memberGrants"),
       ours_only: true,
       why: "when each member was added, which tells a membership given after a user's removal from one before it"},
      {path: ($root + "/config/iam/groups/[^/]+/members\\.json/xl\\.meta/record/key order"),
       ours: ["membergrants"],
       why: "the same key"},
      {path: ($root + "/config/config\\.json/xl\\.meta/record/json/(browser|callhome|lambda_webhook|subnet)"),
       original_only: true,
       why: "sub-systems of features this server does not have; the original takes their defaults when they are absent, and a save here keeps what it stored"},
      {path: ($root + "/config/config\\.json/xl\\.meta/record/key order"),
       original: ["browser", "callhome", "lambda_webhook", "subnet"],
       why: "the same sub-systems"}
    ];

def fits($entry; $a; $b):
  if $entry.ours_only then $a == absent and $b != absent
  elif $entry.original_only then $a != absent and $b == absent
  else only($a; $b; $entry.original // []; $entry.ours // []) end;

# input: an array of structural differences; output: those without a stated reason
def unexplained:
  structure_known as $known
  | [.[] | . as [$path, $a, $b] | select(any($known[]; . as $k | ($path | whole($k.path)) and fits($k; $a; $b)) | not)];

# --- the differences of what one server wrote and the other reads ---------------------------------------------------

def not_found: . == "not found";
def access_denied: type == "string" and startswith("error: ") and contains("Access Denied");
def not_found_404: type == "string" and (. == "404" or endswith("/404"));
def disabled: . == "disabled" or (type == "array" and .[0:1] == ["disabled"]);

def look_known:
  [
    {reader: "original", labels: ["4-handback", "5-again"], path: "/admin/svc/SVCDOOMED[AB]001", either_way: true,
     rule: "tombstone-svc",
     why: "DOS-273: a service account this server deleted is written as a deletion tombstone the way this server writes it; the original answers 'access denied' for it"},
    {reader: "original", labels: ["4-handback", "5-again"], path: "/admin/user/doomed-[ab]", either_way: true,
     rule: "tombstone-user",
     why: "DOS-273: a user this server deleted is written as a deletion tombstone the way this server writes it; the original keeps reading it as a disabled user"},
    {reader: "original", labels: ["4-handback", "5-again"], path: "/admin/users/(SVCDOOMED[AB]001|doomed-[ab])",
     either_way: true, rule: "tombstone-listed",
     why: "DOS-273: the listing of the original shows the tombstone of a deleted user or service account"},
    {reader: "original", labels: ["2-takeover"], path: "/buckets/cfg/settings/cors/CORSRules", rule: "cors-rules",
     why: "the original has no bucket CORS document: the one this server wrote stays on the volume and the original does not read it"},
    {reader: "original", labels: ["2-takeover"], path: "/buckets/cfg/settings/cors/error", rule: "cors-error",
     why: "the original answers that the bucket has no CORS configuration (404) for the document it does not read"}
  ];

# what the older look (`$a`) and the one that differs (`$b`) hold; other values are not accepted, a server error for instance
def holds($rule; $a; $b):
  if $rule == "tombstone-svc" then ($a | not_found) and ($b | access_denied)
  elif $rule == "tombstone-user" then ($a | not_found) and ($b | disabled)
  elif $rule == "tombstone-listed" then $a == absent and $b == null
  elif $rule == "cors-rules" then $a != absent and $a != null and $b == absent
  elif $rule == "cors-error" then $a == absent and ($b | not_found_404)
  else false end;

# input: an array of differences; output: those no entry accepts for the server of kind $reader in the look $seen
def unexpected($reader; $seen):
  look_known as $known
  | [.[] | . as [$path, $a, $b]
     | select(any($known[];
         . as $k
         | $k.reader == $reader and any($k.labels[]; . == $seen) and ($path | whole($k.path))
           and (holds($k.rule; $a; $b) or (($k.either_way // false) and holds($k.rule; $b; $a)))) | not)];

# --- stored records (bed-reader record) ------------------------------------------------------------------------------

def readable: . != null and (has("error") | not);

# what has to be equal between two writers of the same settings: a sealed record differs in its bytes by its keys, so it
# is its plaintext that is compared
def comparable: if readable then with_entries(select(.key | IN("size", "meta keys", "sealed", "hex"))) else . end;

def zero_time: "0001-01-01T00:00:00Z";

# the form of a JSON document: every name in the order written and the values that do not differ from run to run. $ids
# gives each deployment id of the run a name that does not, for the peer keys and the ids inside the peers
def outline($key; $ids):
  if type == "object" then
    if $key == "peers" then
      [if keys_unsorted == keys then "ids sorted" else "ids not sorted" end]
      + ([to_entries[] | [($ids[.key] // .key), (.value | outline(""; $ids))]] | sort_by(.[0]))
    else [to_entries[] | .key as $k | [$k, (.value | outline($k; $ids))]] end
  elif type == "string" then
    if $key == "deploymentID" then $ids[.] // .
    elif test("\\A[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(\\.[0-9]*[1-9])?Z\\z") and . != zero_time
    then "<time>"
    else . end
  else . end;

# jq reads a lone surrogate escape as U+FFFD, so that two different documents would read as one: true when the parsed
# value holds that character and the stored text does not
def lossy($text):
  ($text | explode | index(65533)) == null
  and any(.. | if type == "object" then keys_unsorted[] elif type == "string" then . else empty end;
    explode | index(65533) != null);

# the outline of a JSON record, with whether it is written compactly
def document($ids):
  if readable | not then .
  else . as $record
    | (try [$record.text | fromjson] catch null) as $parsed
    | if $parsed == null then {"not JSON, first bytes": $record.head, "meta keys": $record["meta keys"]}
      elif (($parsed[0] | lossy($record.text))) then {error: "a lone surrogate, which jq cannot keep"}
      else {form: ($parsed[0] | outline(""; $ids)),
            compact: (($parsed[0] | tojson | utf8bytelength) == $record.size),
            "meta keys": $record["meta keys"]} end
  end;

# the keys that are missing for a writer or differ between the writers; input {"original": {key: ..}, "ours": {key: ..}}
def writers_differ($keys):
  . as $written
  | [$keys[] | . as $key
     | {key: $key, original: $written.original[$key], ours: $written.ours[$key]}
     | select((.original | readable | not) or (.ours | readable | not) or .original != .ours)];

# what is wrong with the stored tier configuration (input: bed-reader record) that must hold the account set last
def tier_problems($account; $with_kms):
  if readable | not then ["no readable tier configuration: \(tojson)"]
  elif .sealed != $with_kms then ["sealed is \(.sealed) on a deployment \(if $with_kms then "with" else "without" end) a KMS"]
  else .plain as $plain
    | [$account[] | . as $part | select($plain | contains($part) | not) | "the stored tier configuration does not hold \($part)"]
  end;

# what is wrong with the stored site replication state (input: its JSON) of $site; $ids maps each site to its deployment id
def site_problems($ids; $site; $edited):
  .srState.peers as $peers
  | ($peers | with_entries(.value = [.value.deploymentID, .value.name])) as $got
  | ($ids | to_entries | map({key: .value, value: [.value, .key]}) | from_entries) as $want
  | [if $got != $want then "peers (key: id, name) \($got | tojson), expected \($want | tojson)" else empty end,
     if $edited and (all($peers[]; .["replicate-ilm-expiry"] == true) | not)
     then "the replication of expiry rules is not stored" else empty end,
     if $edited and $site == "siteA" then
       ($peers[$ids.siteB] // {}) as $peer
       | [$peer.sync, $peer.defaultbandwidth.bandwidthLimitPerBucket] as $have
       | if $have != ["enable", 2000000000] then "the edit of siteB is not stored: \($have | tojson)" else empty end
     else empty end];
