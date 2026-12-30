# Test fixtures for `tests/identity_snapshots_5011.rs`

- `test-fixture-client.crt`: a self-signed P-256 certificate made for these tests only
  (`openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -days 36500`, subject
  `CN=ikigai-gonk identity snapshot TEST FIXTURE`). Its private key was discarded when it was
  made: it names no real client and authorizes nothing anywhere. `client add --cert` imports it.
- `v0.24.2/`, `v0.25.0/`, `before-refresh/`: identity files (`gonk/*.json`) in older shapes,
  for `the_backups_older_shapes_leave`. Written BY HAND from the shapes
  `tests/upgrade_from_tags.rs` records for ledger-v0.24.2 (one `grant` per passkey, no people,
  format-1 sessions with `grant`, `urn:cap:exec:git`) and ledger-v0.25.0 (`grants` lists, no
  people, format-1 sessions), and from a grant minted before `ikigai-ledger` 0.23.0 (no
  session-graph tokens) for `client refresh`. No old tag's binary was built to write them, so
  their key order and whitespace are a guess (the design note's decision 10). The public keys,
  the session hash and the invite hash are placeholders, not real credentials.
