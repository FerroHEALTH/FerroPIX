- The post-quantum inventory counts the three TLS certificate rows safe, so
  the badge reads 14/14. IANA has assigned the TLS 1.3 ML-DSA signature
  schemes (0x0904 to 0x0906, draft-ietf-tls-mldsa-06), and tests show the
  listener presenting an ML-DSA-65 certificate and verifying an ML-DSA-65
  client certificate, the XCPD delivery client verifying an ML-DSA-65 chain
  to its trust roots and presenting an ML-DSA-65 identity, and, on Linux,
  the only release target, the same client verifying an ML-DSA-65 chain to
  a platform root.
