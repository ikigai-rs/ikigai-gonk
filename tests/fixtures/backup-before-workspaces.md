# Backups made before saved workspaces were included

Both fixtures were exported by the published arm64 macOS binary from
`ledger-v0.27.2` (gonk 0.1.3). Start the binary with a fresh data home, connect to
its owner socket and run these commands in the ikigai client.

```text
sink urn:iki:store:update content="INSERT DATA { <urn:fixture:default> <urn:fixture:label> \"legacy backup\" . GRAPH <urn:fixture:graph> { <urn:fixture:named> <urn:fixture:label> \"named quad\" . } }"
source urn:iki:gonk:backup
source urn:iki:gonk:backup:chunks
```

The single-file fixture is the unchanged gzip archive renamed to
`backup-before-workspaces.nq.gz`. The chunked fixture is the full snapshot
directory, including the scripts archive the release wrote by default.
