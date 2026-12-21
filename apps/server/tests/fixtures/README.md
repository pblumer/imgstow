# Test fixtures

Only for the TLS test in `smoke.rs`. They protect nothing and must never be
used to serve anything, since anyone can read them here.

- `test-only-ca.pem` is a certificate authority the test client trusts. Its
  key was thrown away after signing.
- `test-only-cert.pem` and `test-only-key.pem` are a server certificate for
  `localhost` and `127.0.0.1`, signed by that authority, and its key.

They were made with OpenSSL. P-256 keys, valid for 100 years:

    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 36500 \
      -subj "/CN=imgstow test-only CA" -addext "basicConstraints=critical,CA:TRUE" \
      -addext "keyUsage=critical,keyCertSign" -keyout ca-key.pem -out test-only-ca.pem
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj "/CN=localhost" \
      -keyout test-only-key.pem -out leaf.csr
    openssl x509 -req -in leaf.csr -CA test-only-ca.pem -CAkey ca-key.pem -days 36500 \
      -extfile leaf.ext -out test-only-cert.pem

`leaf.ext` contains:

    basicConstraints=critical,CA:FALSE
    keyUsage=critical,digitalSignature
    extendedKeyUsage=serverAuth
    subjectAltName=DNS:localhost,IP:127.0.0.1
