# Installation

atrain is a Rust workspace with one binary, `atrain`, that contains both the CLI and
the terminal UI.

## Prerequisites

- **Rust stable** (edition 2024, so Rust **1.85+**). Install with
  [rustup](https://rustup.rs/) if you do not have it.
- **Git** — the archive itself is a Git repository.
- **Git LFS** — required when you push sealed shards to a remote. Local archive
  creation and browsing work without it.
- A Unix-like shell for the examples on this site. Windows is supported by the code
  and CI; adjust paths as needed.

Check your toolchain:

```bash
rustc --version
cargo --version
git --version
git lfs version   # optional, but recommended
```

## Build from source

```bash
git clone https://github.com/liyu1981/atrain.git
cd atrain

cargo build --release --bin atrain
./target/release/atrain --version
```

Install it onto your `PATH`:

```bash
cargo install --path crates/atrain-cli
atrain --version
```

`cargo install --path crates/atrain-cli` builds an optimized binary and copies it to
`~/.cargo/bin`. If you only want to try the tool, the `./target/release/atrain` path
works just as well.

## Release packaging

The repository ships a small helper that builds the release binary and writes a
SHA-256 checksum next to it:

```bash
./scripts/release.sh
# target/release/atrain
# target/release/atrain-<version>-sha256.txt
```

## Cloning an archive repository

If the repository you clone already contains sealed shards tracked by Git LFS, a
normal clone downloads the shard contents. For a code-only checkout where you do not
need the archive data, skip LFS smudge:

```bash
GIT_LFS_SKIP_SMUDGE=1 git clone https://github.com/liyu1981/atrain.git
```

This keeps the checkout small; LFS pointer files remain in place. Do not commit a
pointer-only shard back to the archive.

## Verify the install

```bash
atrain --help
atrain tui --print-keys
```

`--help` lists every command. `tui --print-keys` prints the terminal keymap without
needing an interactive terminal.

Next: [Quick start](quickstart.md).
