"""Minimal systemd $NOTIFY_SOCKET: binds a datagram socket and prints every message (one per line, newlines folded) with a timestamp."""
import socket, sys, os, time
path = sys.argv[1]
if os.path.exists(path): os.unlink(path)
s = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM); s.bind(path); os.chmod(path, 0o777)
print("listening", flush=True)
while True:
    d = s.recv(4096)
    print(d.decode().replace("\n", "|"), flush=True)
