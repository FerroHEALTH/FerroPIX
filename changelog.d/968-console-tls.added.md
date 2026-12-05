- The operator console serves TLS when its `[server.tls]` is set, the same
  table as the server's: the listener offers X25519MLKEM768 first in the TLS
  1.3 key exchange, takes ML-DSA certificates and client certificates, and
  `ferropix-console healthcheck` probes it over TLS. `session.secure_cookie
  = false` is refused on a console that serves TLS. Before, the console
  served plain HTTP only, while the post-quantum inventory claimed a TLS key
  exchange on its listener.
