# The XML answers of the S3 API as JSON, for the repeated read-back comparisons of the compatibility bed. An element with
# children is an object, a name that occurs again makes a list, a leaf is its text. What an SDK client would refuse is an
# error here, and so is a field the comparison needs and does not find: nothing is read as a default.

def hex_digit: if . >= 97 then . - 87 elif . >= 65 then . - 55 else . - 48 end;

def bad($what): error("not an XML document: " + $what);

# input: what follows one "&"
def entity:
  split(";") as $p
  | if ($p | length) < 2 then bad("a bare ampersand") else . end
  | $p[0] as $name
  | (if $name == "lt" then "<" elif $name == "gt" then ">" elif $name == "amp" then "&" elif $name == "quot" then "\""
     elif $name == "apos" then "'"
     elif ($name | test("^#x[0-9A-Fa-f]+$")) then [reduce ($name[2:] | explode[]) as $d (0; . * 16 + ($d | hex_digit))] | implode
     elif ($name | test("^#[0-9]+$")) then [$name[1:] | tonumber] | implode
     else bad("an unknown entity") end) + ($p[1:] | join(";"));

def unescape: split("&") | if length < 2 then .[0] // "" else .[0] + ([.[1:][] | entity] | add) end;

def blank: test("^[ \t\r\n]*$");
# between and around the elements there is nothing
def only_space: if blank then . else bad("text beside the elements") end;

def add_child($name; $value):
  if has($name) then .[$name] = (if (.[$name] | type) == "array" then .[$name] + [$value] else [.[$name], $value] end)
  else .[$name] = $value end;

# input: the open elements; an element ends
def closed($name; $value):
  if length == 1 and .[0].children != {} then bad("a second root") else . end
  | .[-1].children |= add_child($name; $value);

# input: the document; output: what its root element holds
def xml:
  if any(explode[]; . < 32 and . != 9 and . != 10 and . != 13) then bad("a control character") else . end
  | (ltrimstr("﻿") | split("<")) as $chunks
  | (($chunks[0] // "") | only_space) as $_
  | reduce $chunks[1:][] as $chunk ([{name: "", children: {}, text: ""}];
      # by parts, not by positions: jq releases differ in whether index counts bytes or characters
      ($chunk | split(">")) as $parts
      | if ($parts | length) < 2 and ($chunk | endswith(">") | not) then bad("an unfinished tag") else . end
      | ($parts[0] // "") as $tag
      | ($parts[1:] | join(">")) as $text
      | if $tag == "" then bad("an empty tag")
        elif $tag | startswith("!") then bad("a comment or a character section, which this reader does not take")
        elif $tag | startswith("?") then ($text | only_space) as $_ | .
        elif $tag | startswith("/") then
          if length < 2 or .[-1].name != ($tag[1:] | rtrimstr(" ")) then bad("an element closed out of turn") else . end
          | ($text | only_space) as $_
          | .[-1] as $done
          | if $done.children != {} and ($done.text | blank | not) then bad("text beside the elements") else . end
          | .[0:-1]
          | closed($done.name; if $done.children == {} then ($done.text | unescape) else $done.children end)
        elif $tag | endswith("/") then ($text | only_space) as $_ | closed($tag[0:-1] | split(" ")[0]; "")
        else . + [{name: ($tag | split(" ")[0]), children: {}, text: $text}] end)
  | if length != 1 or (.[0].children | length) != 1 then bad("not one root element")
    else .[0].children | to_entries[0]
    | if .key == "Error" then error("an error document where an answer was due") else .value end
    end;

# a part of an answer that may occur once, again or not at all, as a list
def list: if . == null or . == "" then [] elif type == "array" then . else [.] end;
# an element that holds other elements, and may be empty or absent
def section: if . == null or . == "" then {} elif type == "object" then . else error("not a section: \(tojson)") end;
# fields the comparison is made of
def required: if type == "string" and . != "" then . else error("a required field is missing or empty") end;
def text: if type == "string" then . else error("a field is missing") end;
def flag: if . == "true" then true elif . == "false" then false else error("not true or false: \(tojson)") end;

# a header of the response as the member of the answer it is; $headers is the header block
def with_header($headers; $name; $member):
  [$headers | split("\n")[] | sub("\r$"; "") | capture("^(?<name>[^:]+): ?(?<value>.*)$")
    | select((.name | ascii_downcase) == $name) | .value] as $found
  | if $found == [] then . else .[$member] = $found[0] end;

def hex_byte($token): ($token[1:2] | explode[0] | hex_digit) * 16 + ($token[2:3] | explode[0] | hex_digit);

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
    if ($token | length) == 3 and ($token | startswith("%")) then .bytes += [hex_byte($token)]
    else .out += (.bytes | from_utf8) + $token | .bytes = [] end)
  | .out + (.bytes | from_utf8);
# names are encoded only when the answer declares it, as SDK clients take them
def decoded($encoded): if $encoded then urldecode else . end;

# an entry of a version listing as SDK clients show it: a delete marker has no entity tag, size or storage class there,
# whatever elements the server writes into it
def listed_entry($marker; $encoded):
  .Key |= decoded($encoded)
  | if $marker then del(.ETag, .Size, .StorageClass) else . end
  | . + {marker: $marker};
def listed_entry($marker): listed_entry($marker; true);
# the same of an entry of an answer: its key, its version and whether it is the latest have to be there
def version_entry($marker; $encoded):
  (.Key | required) as $_ | (.VersionId | required) as $_ | (.IsLatest | flag) as $_
  | listed_entry($marker; $encoded);
