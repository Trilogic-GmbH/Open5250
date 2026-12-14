# Contributing

Run these checks at the workspace root with stable Rust.

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets
cargo test --locked --workspace
cargo deny check advisories licenses sources
```

Install cargo-deny separately with `cargo install cargo-deny --locked`. Use synthetic test data only. Keep host-specific business rules out of the terminal. Add regression tests for protocol changes. Regenerate the EBCDIC tables with the scripts in tools and run cargo fmt afterwards.

## Release checklist

1. Review the changelog, license notices, dependency checks and the CI matrix. Test the connection dialog, test pattern and a synthetic host session on each platform.
2. Update the workspace version and lockfile together. Use a matching v-prefixed tag on the reviewed main commit.
3. The tag workflow creates a draft GitHub release. Check each archive, its SHA-256 digest and the included notices. Verify the executable version and launch it before publishing manually. Binaries are unsigned.
4. To reproduce a package locally, run the following from the root with Python 3.11 or newer.

```sh
cargo install cargo-about --version 0.9.3 --features cli --locked
cargo about generate --locked --workspace -o THIRD-PARTY.txt about.hbs
python3 tools/package.py
```
