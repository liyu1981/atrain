# Vendored wa-sqlite (FTS5-enabled)

Upstream: https://github.com/rhashimoto/wa-sqlite at commit
`205eed588e60ac43401292df6583dbdc7c7fe966`.

The npm `wa-sqlite@1.0.0` prebuilt wasm does **not** include SQLite's FTS5
module (`CREATE VIRTUAL TABLE ... USING fts5` fails with "no such module:
fts5"), and atrain's search layer requires `parts_fts` (see
`crates/atrain-core/src/query.rs`). We therefore rebuilt the async build from
source with `-DSQLITE_ENABLE_FTS5` (SQLite 3.53.0):

```sh
git clone https://github.com/rhashimoto/wa-sqlite.git /tmp/wa-sqlite-src
cd /tmp/wa-sqlite-src
docker run --rm -v "$PWD":/src -w /src emscripten/emsdk:latest \
  bash -lc "make -j4 WASQLITE_EXTRA_DEFINES=-DSQLITE_ENABLE_FTS5"
```

Only the files needed by the app are vendored: `dist/wa-sqlite-async.{mjs,wasm}`,
`src/{sqlite-api,sqlite-constants,VFS,FacadeVFS}.js`, and
`src/examples/MemoryVFS.js`.

The web viewer runs SQLite over `MemoryVFS` and persists the database file
bytes to OPFS itself (see `src/db/`), so no worker or COOP/COEP headers are
required on GitHub Pages.
