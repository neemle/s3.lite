# The payloads of the compatibility bed, made once and kept as files under $PAYLOADS. Sourced, not run.

MIB=1048576
SSEC_KEY=0123456789abcdef0123456789abcdef
SSEC_KEY2=fedcba9876543210fedcba9876543210

# noise <size> <seed>: prints the file of <size> bytes, incompressible in the first 70000 (Reed-Solomon and bitrot work on
# real data there) and zeros after; the same size and seed give the same bytes
noise() {
  local n=$1 seed=$2 file="$PAYLOADS/noise-$1-$2" head=$(($1 < 70000 ? $1 : 70000)) part
  # written aside and moved: jobs side by side may ask for the same bytes. The name is taken here, a redirection of a
  # program expands $BASHPID in that program's process
  part=$file.$BASHPID
  if [ ! -f "$file" ]; then
    LC_ALL=C awk -v n="$head" -v seed="$seed" 'BEGIN {
      x = (seed * 2654435 + 12345) % 2147483647
      for (i = 0; i < n; i++) { x = (x * 48271) % 2147483647; printf "%c", int(x / 8388608) }
    }' >"$part"
    head -c $((n - head)) /dev/zero >>"$part"
    mv "$part" "$file"
  fi
  printf '%s\n' "$file"
}

# text <size> <seed>: compressible text, different at every offset so that a wrong range is seen
text() {
  local file="$PAYLOADS/text-$1-$2" part
  part=$file.$BASHPID
  if [ ! -f "$file" ]; then
    LC_ALL=C awk -v n="$1" -v seed="$2" 'BEGIN {
      for (i = 0; n > 0; i++) {
        line = sprintf("%08d seed %d the quick brown fox jumps over the lazy dog\n", i, seed)
        printf "%s", substr(line, 1, n)
        n -= length(line)
      }
    }' >"$part"
    mv "$part" "$file"
  fi
  printf '%s\n' "$file"
}

# literal <text>: the file holding exactly these bytes
literal() {
  local file
  file="$PAYLOADS/literal-$(printf '%s' "$1" | sha256sum | cut -c1-32)"
  # written aside and moved: jobs side by side may ask for the same bytes
  if [ ! -f "$file" ]; then
    printf '%s' "$1" >"$file.$BASHPID"
    mv "$file.$BASHPID" "$file"
  fi
  printf '%s\n' "$file"
}

# hex_b64 <hex digits>
hex_b64() { printf '%b' "$(sed 's/../\\x&/g' <<<"$1")" | base64; }

# crc32c_b64 <file>: CRC-32C (reflected polynomial 0x82f63b78) as the checksum header carries it
crc32c_b64() {
  local hex
  hex=$(od -An -v -tu1 "$1" | awk '
    BEGIN {
      for (i = 0; i < 256; i++) {
        c = i
        for (k = 0; k < 8; k++) c = (c % 2) ? xor(int(c / 2), 2197175160) : int(c / 2)
        table[i] = c
      }
      crc = 4294967295
    }
    { for (f = 1; f <= NF; f++) crc = xor(table[xor(crc % 256, $f)], int(crc / 256)) }
    END { printf "%08x", xor(crc, 4294967295) }')
  hex_b64 "$hex"
}

# crc64nvme_b64 <file>: CRC-64/NVME (reflected polynomial 0x9a6c9329ac4bc9b5); small payloads only
crc64nvme_b64() {
  local crc=-1 byte bit
  for byte in $(od -An -v -tu1 "$1"); do
    crc=$((crc ^ byte))
    for bit in 1 2 3 4 5 6 7 8; do
      # the shift of bash keeps the sign: the mask drops it
      crc=$((((crc >> 1) & 0x7fffffffffffffff) ^ (0x9a6c9329ac4bc9b5 & -(crc & 1))))
    done
  done
  hex_b64 "$(printf '%016x' $((crc ^ -1)))"
}

# ssec_key_of <object name>: the customer key an object needs, derived from its name; nothing when it needs none
ssec_key_of() {
  case $1 in
    *ssec2*) printf '%s' "$SSEC_KEY2" ;;
    *ssec*) printf '%s' "$SSEC_KEY" ;;
  esac
}
