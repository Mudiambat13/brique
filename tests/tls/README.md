Certificates for the tests of `https`, made with OpenSSL. `server.key` is public on
purpose: nobody must trust `ca.pem`, whose own key was thrown away.

| File | |
|---|---|
| `good.pem` | for `localhost` and `127.0.0.1`, signed by `ca.pem`, until 2100 |
| `expired.pem` | the same, until 2021 |
| `other.pem` | for `other.example` |
| `alone.pem` | signed by nobody else |
