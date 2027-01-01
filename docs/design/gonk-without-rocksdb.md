# Can gonk build without RocksDB by default?

Design spike, 2027-01-01 (ledger #5147). Design only: no code changes. The sibling note for
the cli is ikigai-cli's `docs/design/no-cxx-default-build.md` (ledger #5133/#5146). The
published ikigai-cli 0.8.2 is the release that builds without RocksDB.

**Short answer: not by default. Keep RocksDB in gonk's default build.** One line turns
RocksDB on, and removing it is mechanically easy (section 1). But the store is what gonk is
*for*. oxigraph 0.5 offers no other durable backend. A gonk without RocksDB would hold every
ledger in memory and lose it when the process stops (section 2). The way to take clang and
libclang out of gonk runbooks is a prebuilt gonk binary, not a build without the store
(decisions 1 and 3).

## 0. What was measured, where

- **Commit:** `f9b4de9c987fb9430cdad2c4569eb3ea080062a6` (main, "Hide ledger and item write
  forms when JavaScript is off (#565)"). ikigai-gonk 0.1.6, ikigai-store 0.7.3, oxigraph
  0.5.13, oxrocksdb-sys 0.5.13.
- **Clean clones:** `git clone https://github.com/ikigai-rs/ikigai-gonk` at that commit,
  twice. Each build got its own new `CARGO_TARGET_DIR`. The crates.io registry was already
  downloaded (`cargo fetch` first), so the times below do not include downloads.
- **Machine:** Linux 7.2.15 x86_64, 11th Gen Intel Core i7-11800H @ 2.30GHz, **16 logical
  cores**, 62 GiB RAM, a shared workstation (other jobs may have been running).
- **Toolchain:** rustc 1.100.1 (20ddd0171 2026-11-25), cargo 1.100.1, Ubuntu clang 18.1.3.
- **Build:** `cargo build --release` in the repository's release profile, timed with
  `/usr/bin/time -v`. "Peak memory" is `Maximum resident set size`. That is the largest
  single process in the build tree (one `rustc` or the C++ compiler), not the sum of
  parallel jobs.
- **The build without RocksDB** is a scratch patch that is not in this PR. It drops
  `"persistent"` from the `ikigai-store` line in `Cargo.toml`. It also swaps the three
  calls that open a directory for in-memory ones, because they do not compile without
  `persistent`:
  - `DurableStore::open_shared_declaring` in `src/main.rs:478` becomes
    `in_memory_shared_declaring`.
  - `DurableStore::open` in `src/backup.rs:2440`, the restore target, becomes `in_memory`.
  - `Store::open` in `src/backup/chunked.rs:570`, the chunked restore's staging store,
    becomes `Store::new`.

  With `--offline`, cargo then drops five packages from the lock: `oxrocksdb-sys`,
  `bindgen`, `clang-sys`, `cexpr` and `libloading`. Nothing else changes. The patch is a
  way to measure cost. It is not a build anyone should run (section 2).

## 1. What turns RocksDB on

`cargo tree -i oxrocksdb-sys -e features --locked` shows that exactly **one** edge turns on
`oxigraph feature "rocksdb"`:

```text
├── oxigraph feature "oxrocksdb-sys"
│   └── oxigraph feature "rocksdb"
│       └── ikigai-store feature "persistent"
│           └── ikigai-gonk v0.1.6
```

That edge is gonk's own `Cargo.toml` line
`ikigai-store = { version = "0.7.3", features = ["persistent", "text-index"] }`, and
ikigai-store 0.7.3 declares `persistent = ["oxigraph/rocksdb"]`. oxigraph reaches gonk through
ikigai-browse, ikigai-engine, ikigai-intray, ikigai-shacl, ikigai-sparql (through
ikigai-layers), ikigai-store and gonk's own `oxigraph` line. **None** of those edges enables
`oxigraph feature "default"` (its default is `["rocksdb"]`). The output has no
`oxigraph feature "default"` line at all. The dev-dependency `ikigai-layers` with its `host`
feature does not turn it on either. Once `persistent` is removed, `cargo tree -i oxrocksdb-sys`
answers "did not match any packages", including the dev graph.

⚠ **A stale manifest comment.** `Cargo.toml` says `ikigai-intray` "brings `oxigraph` with
DEFAULT FEATURES" (in the note above the `ikigai-intray` pin, around line 900). That is no
longer true. ikigai-intray 0.8.0's manifest has
`[dependencies.oxigraph] default-features = false`, and the feature tree above agrees.
Fixing the comment is decision 5.

In `ikigai-store`, `persistent` gates `Store::open`, `DurableStore::open`, `open_shared` and
`open_shared_declaring` (`src/store.rs:368`, `:392`, `:426`). With the feature off, the only
constructors left are `in_memory`, `in_memory_shared` and `in_memory_shared_declaring`.
**oxigraph 0.5 has no durable backend other than RocksDB**, so without `persistent` nothing
gonk keeps in the dataset survives the process.

## 2. Gonk's state: what is lost when the process stops, and what reads it back

| State | Where it lives | Backend | Lost if the process stops? (today / without RocksDB) | What reads it back |
|---|---|---|---|---|
| **The dataset**: every ledger's named graph (`urn:iki:ledger:graph:{name}`: items, comments, history, claims, graveyard, session graphs), browse's graph (`urn:iki:browse:graph:default`), the onboarding invites graph (`urn:iki:onboard:graph:invites`) | `~/.ikigai/store` | **RocksDB**, through `DurableStore::open_shared_declaring` (`src/main.rs:478`) | Nothing / **everything** | gonk at start (that open), then every ledger, browse, review-queue and page read; the backup streams it into an archive (`backup::Dataset`) |
| The ledgers' word index (ledger #4130) | under the store directory (`text_index::dir`) | tantivy, pure Rust, files | Nothing / nothing it cannot rebuild, because it is derived from the dataset | `with_text_index` at start; ledger search |
| Identity and doors: server key, QUIC clients, grants, invites, passkey sessions, passkey revocations | gonk's config directory: `server.key`, `clients.json`, `grants.json`, `invites.json`, `sessions.json`, `passkeys.log` (`src/quic.rs:121-196`, `src/identity.rs:1104`) | plain files under a `FileLock` | Nothing / nothing | the doors at start and on each admission. ⚠ Without the dataset these would point at ledgers, invites and people the store no longer has |
| Layers and feeds: cursors, subscription, join record | `cursors.json`, `subscription.json`, `joined.json` (`src/layers_view.rs`, `src/feeds_join.rs`) | files | Nothing / nothing | the layers view and feed join at start |
| Scripts | `~/.ikigai/scripts` (`gonk.script.dir`, ledger #939) | files | Nothing / nothing | the script library; the backup's scripts archive |
| Backups | `~/.ikigai/backups`: `gonk-store-*.nq.gz`, `gonk-scripts-*.json.gz`, sidecars, chunked snapshots (`manifest.json`, `rehearsal.json`) | files; **N-Quads, engine-neutral** | Nothing / nothing | the restore (`urn:iki:gonk:restore`), which today writes a **RocksDB** store (`src/backup.rs:2440`, `src/backup/chunked.rs:570`); the rehearsal |
| Logs: `gonk.log`, access-log segments (`ikigai_log::AccessLog`) | files | files | Nothing / nothing | operators; the access pages |
| Caches, throttle windows, in-flight requests | process memory | none | Lost today, and that is by design | nothing |
| Configuration | `config.toml` | the operator's file | n/a | gonk at start |

So **only one kind of state needs a durable RDF store: the dataset.** It is also the state
that matters most. Everything else is already plain files and does not care about the
backend. Without RocksDB, a gonk restart would lose every ledger item, comment, claim and
decision, browse's annotations, and the outstanding invites graph. It would then come up
empty while its grants and sessions files still named the people and ledgers it used to
hold. This is the "archive that quietly forgets" failure that the cli's note rules out, and
for gonk it is the whole product. **A default build that runs on an in-memory store is not
an option.**

What could live elsewhere:

- **Nothing in the dataset could move to files without rewriting its readers.** The ledgers
  are read through SPARQL and `ikigai-ledger` over `ikigai-store`.
- **A different durable backend for the same store could work.** One example is an in-memory
  oxigraph loaded at start from an N-Quads snapshot, plus an append-only journal of
  committed updates. That design belongs in `ikigai-store` (it would be a new `persistent-*`
  feature), not in gonk. Its costs are decision 2's. I did not build or measure it.

## 3. Measurements, with and without RocksDB

Release builds on clean target directories (section 0). There are two runs with RocksDB and
one without.

| | With RocksDB (run 1 / run 2) | Without RocksDB | Change |
|---|---|---|---|
| Wall time | 4:52.31 / 4:54.25 | **3:27.65** | −29% |
| CPU time (user + system) | 4154 s / 4184 s | **2144 s** | −48% |
| Peak RSS (largest single process) | 2,654,844 KB / 2,595,752 KB | 2,648,360 KB | none: the largest process is a Rust crate (`ikigai-xslt`, `tantivy`), not RocksDB |
| Binary size (`target/release/ikigai-gonk`, not stripped) | 102,285,512 B | **91,283,632 B** | −11.0 MB (−10.8%) |
| `size` text / data / bss | 78,114,422 / 1,494,888 / 211,180 | 69,368,860 / 1,396,304 / 28,236 | |
| Links `libstdc++` (`ldd`) | yes | **no** | |
| Target directory after the build | 1.8 GB | 1.6 GB | |
| Lock packages | — | 5 fewer: `oxrocksdb-sys`, `bindgen`, `clang-sys`, `cexpr`, `libloading` | |

**RocksDB is on the critical path.** `cargo build --timings` (run 2) shows `oxrocksdb-sys`'s
build script starting at 20.7 s and running for **208.2 s**. That is the longest single unit in
the build, ahead of `ikigai-xslt` at 175 s and `tantivy` at 108 s. The `ikigai-gonk` crate
itself could not start until 254.6 s. `bindgen` and `clang-sys` add about 10 s more before
it. Without RocksDB the longest unit is `ikigai-xslt` at 105 s. The same crate took 175 s
while RocksDB's C++ was compiling beside it.

**Toolchain.** Each tree was built (`cargo build`, debug, fresh target) with `CXX=/bin/false`
and `LIBCLANG_PATH=/nonexistent`:

- **With RocksDB it fails:** `error: failed to run custom build command for 'oxrocksdb-sys v0.5.13'`,
  after `"/bin/false" "-E" …` failed compiler detection.
- **Without RocksDB it succeeds:** `Finished 'dev' profile … in 2m 42s`.

So a build without RocksDB needs **no C++ compiler and no libclang**. It **still needs a C
compiler.** `aws-lc-sys` (through `aws-lc-rs`, from `ikigai-quic` and `quinn-proto`), `ring`,
`psm` and `stacker` are all still in the graph. This is the same finding as the cli note's.
`docs/fresh-machine.md` would go from `build-essential clang libclang-dev` to
`build-essential`.

Not measured, and needed before decision 2 could be taken:

- the resident memory of an in-memory store holding the live dataset (361,607 quads, about
  80 MB of N-Quads, 2026-10);
- how long that store takes to load at start;
- how it behaves under gonk's write load.

The README's rehearsal figures (peak memory about 30 times the N-Quads bytes while restoring
into RocksDB) measure the loader, not a resident in-memory store, so they are not a
substitute.

## 4. What upgrading an existing host would need

Rule: an upgrade works from **any** older release.

Every existing gonk host has a RocksDB directory at `~/.ikigai/store`. A binary without
RocksDB cannot open it, not even to read it, because the format is RocksDB's and the reader
is C++.

- **Keep** (decision 1): nothing changes. Upgrades stay as they are.
- **Opt-in** (a `rocksdb` feature that is off by default): a default build on an upgraded
  host must **refuse to start**. It must exit with one line naming the store and the exact
  reinstall command (`--features rocksdb`), and leave the directory untouched. That is what
  the cli does for `browse.root`. It must never start on an empty in-memory dataset. Every
  existing host then needs the feature on, so every gonk runbook keeps clang and libclang
  anyway. The only people who gain are those building gonk who do not run it, which is
  CI and contributors (decision 4).
- **Replace** (a new durable backend without C++): the data has to cross from RocksDB to the
  new format once.
  - **The path that exists:** the old gonk takes a backup (`urn:iki:gonk:backup`, an
    engine-neutral `gonk-store-*.nq.gz`). Every release tagged from `ledger-v0.18.0` on
    ships `src/backup.rs`. Then the new gonk restores it (`urn:iki:gonk:restore`, by name
    or piped) into the new backend. Today the restore writes RocksDB
    (`src/backup.rs:2440`, `src/backup/chunked.rs:570`). Its target would have to become
    the new backend.
  - **The catch:** if the operator upgraded the binary without taking a backup first, the
    new gonk cannot export the old store. Either the new release keeps a `rocksdb` feature
    only for the migration, so upgraders still need C++ once, or the operator has to put an
    old binary back to take the backup.
  - Gonk's upgrade status (`src/upgrade.rs`, `urn:iki:gonk:upgrade:status`) is where a
    "this store is RocksDB; here is the command" line would go.

## 5. Decisions for Brian

1. **Keep RocksDB in gonk's default build.** *Recommendation: yes.* It is the only durable
   backend oxigraph 0.5 has, and the dataset is the one kind of gonk state that needs one
   (section 2). *Cost:* gonk runbooks (`docs/fresh-machine.md`, ikigai-gonk-starter's
   `worker/README.md`) keep `clang libclang-dev` and a C++ compiler. A clean release build
   keeps spending about 85 s more wall time and about 2,000 s more CPU (+41% and +94% over
   the build without RocksDB). The binary stays 11 MB larger and keeps linking `libstdc++`.
   CI keeps its `free-disk` step (`.github/workflows/ci.yml:12`).

2. **Replace RocksDB with a durable backend without C++.** *Recommendation: not now.*
   Reopen it if oxigraph ships a persistent backend that is pure Rust, or if the build
   cost starts to hurt more than the items below. *Cost:*
   - a new backend in `ikigai-store`: a snapshot and journal over the in-memory store,
     with crash safety, compaction and the single-writer lock RocksDB gives gonk today
     (`docs/fresh-machine.md`: "One process holds the store");
   - the whole dataset resident in RAM, and a load at every start, neither of them
     measured yet (section 3);
   - every performance figure in the README measured again, since they are RocksDB's;
   - a data migration for every host, with the backup-first catch of section 4.

   The gain is decision 1's cost, reversed.

3. **Take clang off the runbooks with a prebuilt gonk binary for Linux too.**
   *Recommendation: yes.* Most of this exists. gonk's `release.yml` already attaches a signed
   macOS binary to every `ledger-v*` tag, and the shared workflow it calls
   (`ikigai-rs/.github`, `release-binaries.yml`) already builds the cli's `x86_64` and
   `aarch64` Linux binaries, RocksDB included, in a container that sets the floor at glibc
   2.28. ikigai-cli has shipped them since 0.8.0 (ledger #5130, #5157). *Cost:*
   - two more targets and `clang-devel` in gonk's `release.yml`, proved by a dry run;
   - systems with a glibc older than 2.28, and musl hosts, still build from source with clang;
   - `docs/fresh-machine.md` and the starter's worker README split into "download" and
     "build from source", with the checksum check the macOS archive already has;
   - Linux archives are not signed. They carry a SHA-256 sum and a build attestation.

4. **A `rocksdb` feature that is on by default, so CI and contributors can opt out.**
   *Recommendation: no, for now.* The opt-out build could only serve tests, and the server
   it builds must refuse to start (section 4). *Cost if done:*
   - `cfg` on the three calls that open a directory (section 0), plus a refusal at start;
   - a CI job for the build without RocksDB;
   - tests that open a real store (the restore tests, `src/mirror.rs:2312`) gated on the
     feature, so the fast build tests less of the real path.

   The saving is about 85 s of wall time and 2,000 s of CPU per clean CI build, on top of
   a suite that already takes far longer.

5. **Correct the stale `ikigai-intray` comment in `Cargo.toml`.** It claims intray brings
   oxigraph with default features, which is section 1's finding. *Recommendation: yes, as a
   follow-up item; this spike changes no code or manifest.* *Cost:* one comment edit. Its
   only effect is that the next person looking for RocksDB's source reads the right line.
