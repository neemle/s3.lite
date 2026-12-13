# The XML answers of the S3 API as JSON, for the repeated read-back comparisons of the compatibility bed. An element with
# children is an object, a name that occurs again makes a list, a leaf is its text.

def unescape:
  gsub("&lt;"; "<") | gsub("&gt;"; ">") | gsub("&quot;"; "\"") | gsub("&#34;"; "\"") | gsub("&apos;"; "'")
  | gsub("&#39;"; "'") | gsub("&#x0?[Dd];"; "\r") | gsub("&#x0?[Aa];"; "\n") | gsub("&#x9;"; "\t") | gsub("&amp;"; "&");

def add_child($name; $value):
  if has($name) then .[$name] = (if (.[$name] | type) == "array" then .[$name] + [$value] else [.[$name], $value] end)
  else .[$name] = $value end;

# input: the document; output: what its root element holds
def xml:
  . as $document
  | reduce ($document | split("<"))[1:][] as $chunk ([{name: "", children: {}, text: ""}];
      # by parts, not by positions: jq releases differ in whether index counts bytes or characters
      ($chunk | split(">")) as $parts
      | if ($parts | length) < 2 and ($chunk | endswith(">") | not) then error("not an XML document") else . end
      | $parts[0] as $tag
      | ($parts[1:] | join(">")) as $text
      | if ($tag | startswith("?")) or ($tag | startswith("!")) then .
        elif $tag | startswith("/") then
          if length < 2 or .[-1].name != ($tag[1:] | rtrimstr(" ")) then error("not an XML document") else . end
          | .[-1] as $done
          | .[0:-1]
          | .[-1].children |= add_child($done.name;
              if $done.children == {} then ($done.text | unescape) else $done.children end)
        elif $tag | endswith("/") then .[-1].children |= add_child($tag[0:-1] | split(" ")[0]; "")
        else . + [{name: ($tag | split(" ")[0]), children: {}, text: $text}] end)
  | if length != 1 or (.[0].children | length) != 1 then error("not an XML document")
    else .[0].children | to_entries[0].value end;

# a part of an answer that may occur once, again or not at all, as a list
def list: if . == null or . == "" then [] elif type == "array" then . else [.] end;

def hex_digit: if . >= 97 then . - 87 elif . >= 65 then . - 55 else . - 48 end;

# UTF-8 bytes as text
def from_utf8:
  reduce .[] as $b ({out: [], code: 0, more: 0};
    if .more > 0 then
      .code = .code * 64 + ($b % 64) | .more -= 1 | if .more == 0 then .out += [.code] else . end
    elif $b < 128 then .out += [$b]
    elif $b < 224 then .code = $b % 32 | .more = 1
    elif $b < 240 then .code = $b % 16 | .more = 2
    else .code = $b % 8 | .more = 3 end)
  | .out | implode;

# a name of a listing with encoding-type=url
def urldecode:
  reduce (gsub("\\+"; " ") | scan("%[0-9A-Fa-f]{2}|[^%]+|%")) as $token ({out: "", bytes: []};
    if ($token | length) == 3 and ($token | startswith("%")) then
      .bytes += [($token[1:2] | explode[0] | hex_digit) * 16 + ($token[2:3] | explode[0] | hex_digit)]
    else .out += (.bytes | from_utf8) + $token | .bytes = [] end)
  | .out + (.bytes | from_utf8);

# an entry of a version listing as SDK clients show it: a delete marker has no entity tag, size or storage class there,
# whatever elements the server writes into it
def listed_entry($marker):
  .Key |= urldecode
  | if $marker then del(.ETag, .Size, .StorageClass) else . end
  | . + {marker: $marker};
