"""madmin EncryptData / DecryptData (madmin-go encrypt.go) for the admin REST calls of the smoke suite.

Some madmin request bodies and response bodies are encrypted with the root secret key (add-user, add-service-account,
set-config-kv, tier add, set-remote-target, site-replication/add; responses of list-users, list-service-accounts,
get-config-kv, add-service-account). This module is the single isolated step that produces/reads them, so the day the admin
REST takes plain JSON over standard auth these calls only drop the `enc=True` / `.decrypted()` of w2lib.admin.

Format: salt(32) || algorithm id(1) || stream nonce(8) || sio-go STREAM fragments. Key = argon2id(password, salt, t=1,
m=64 MiB, p=4, 32 bytes). Algorithm id 0x00 = AES-256-GCM, 0x01 = ChaCha20-Poly1305. STREAM: AEAD nonce = stream nonce || LE32
counter; counter 0 seals the empty message (that 16 byte tag is the base associated data), data fragments of 16 KiB are numbered
from 1 and use associated data flag || tag (flag 0x00, 0x80 for the final fragment).

CLI: madmin_enc.py enc|dec SECRET < in > out
"""
import os
import struct
import sys

from argon2.low_level import Type, hash_secret_raw
from cryptography.hazmat.primitives.ciphers.aead import AESGCM, ChaCha20Poly1305

BUF = 1 << 14
TAG = 16
AES_GCM, CHACHA = 0x00, 0x01


def _key(password, salt):
    return hash_secret_raw(password.encode(), salt, time_cost=1, memory_cost=64 * 1024, parallelism=4, hash_len=32,
                           type=Type.ID, version=19)


def _aead(alg, key):
    return AESGCM(key) if alg == AES_GCM else ChaCha20Poly1305(key)


def _nonce(n8, counter):
    return n8 + struct.pack("<I", counter)


def encrypt(password, data, alg=AES_GCM):
    salt, n8 = os.urandom(32), os.urandom(8)
    aead = _aead(alg, _key(password, salt))
    tag = aead.encrypt(_nonce(n8, 0), b"", b"")
    out, counter, pos = [salt, bytes([alg]), n8], 1, 0
    while True:
        chunk = data[pos:pos + BUF]
        last = len(data) - pos <= BUF
        out.append(aead.encrypt(_nonce(n8, counter), chunk, (b"\x80" if last else b"\x00") + tag))
        if last:
            return b"".join(out)
        pos += BUF
        counter += 1


def decrypt(password, blob):
    if len(blob) < 32 + 1 + 8 + TAG:
        raise ValueError("madmin: data stream contains unexpected header")
    salt, alg, n8, rest = blob[:32], blob[32], blob[33:41], blob[41:]
    if alg not in (AES_GCM, CHACHA):
        raise ValueError(f"madmin: unsupported encryption algorithm id {alg}")
    aead = _aead(alg, _key(password, salt))
    tag = aead.encrypt(_nonce(n8, 0), b"", b"")
    out, counter, pos, frag = [], 1, 0, BUF + TAG
    while True:
        last = len(rest) - pos <= frag
        chunk = rest[pos:pos + frag]
        out.append(aead.decrypt(_nonce(n8, counter), chunk, (b"\x80" if last else b"\x00") + tag))
        if last:
            return b"".join(out)
        pos += frag
        counter += 1


def is_encrypted(blob):
    return len(blob) > 32 and blob[32] in (0x00, 0x01, 0x02)


if __name__ == "__main__":
    mode, secret = sys.argv[1], sys.argv[2]
    src = sys.stdin.buffer.read()
    sys.stdout.buffer.write(encrypt(secret, src) if mode == "enc" else decrypt(secret, src))
