"""TLS handshake probe: for each SNI name print the served leaf CN and whether it verifies against the CA.
usage: tls_probe.py <host> <port> <ca.crt> <sni>...   (an empty SNI '-' connects without server_name)"""
import socket, ssl, sys, subprocess

host, port, ca = sys.argv[1], int(sys.argv[2]), sys.argv[3]
for sni in sys.argv[4:]:
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.check_hostname = False
    ctx.verify_mode = ssl.CERT_REQUIRED
    ctx.load_verify_locations(ca)
    try:
        with socket.create_connection((host, port), timeout=5) as s:
            with ctx.wrap_socket(s, server_hostname=None if sni == "-" else sni) as t:
                cert = t.getpeercert()
                cn = dict(x[0] for x in cert["subject"])["commonName"]
                print(f"sni={sni} -> CN={cn} verified=yes version={t.version()} alpn={t.selected_alpn_protocol()}")
    except Exception as e:
        print(f"sni={sni} -> FAIL {type(e).__name__}: {e}")
