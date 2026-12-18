# Contributing to fh_data

`fh_data` is one of the eight independently maintained FastHIL open-source
foundation libraries (`fh_data`, `fh_rpc`, `fh_bus`, `fh_rt`, `fh_sup`,
`fh_io`, `fh_fmi`, `fh_ui_kit`). Contributions must keep the public API snapshot
(`api/fh_data.api`), documentation, tests and benchmark gates in sync.

## Baseline requirements

- Pure safe Rust (no `unsafe` in library code), little-endian targets only,
  single document ≤ 4 GiB, nesting depth ≤ 128, deterministic output, no
  locks/background threads/global subscriber initialization.
- `tracing = "0.1"` and `getrandom = "0.4"` are mandatory default dependencies
  (not optional features). All hot paths only emit `trace`-level spans behind
  `tracing::span_enabled!(Level::TRACE)`, use static/borrowed fields, and must
  keep the no-subscriber overhead ≤ 1% with no added heap allocation
  (`python3 bench/tracing_overhead.py`). Span fields are
  `fh.trace_id` / `fh.span_id` / `fh.parent_span_id` / `fh.trace_flags`; error
  events carry `code` / `pos` / `operation` / `format` / `bytes`
  (see `docs/adr/0003-tracing-baseline.md`).
- No FH-domain schema semantics in this library (owned by FastHIL `fh_spec`);
  0.4.0 adds optional domain-neutral schema descriptors/validation under
  `feature = "schema"` (zero third-party dependencies; off by default). The
  library does not track `Cargo.lock` (consuming workspaces lock transitive
  dependencies).
- Format support (`json` / `toml` / `msgpack`) is enabled by default via
  `formats`; since 0.4.0 `formats` no longer enables `serde` (`json`/`msgpack`/
  `schema` add no third-party dependencies; `toml` uses `toml_edit` parse
  features only); `default-features = false` removes format/`serde`/`schema`
  dependencies but retains the required `tracing`/`getrandom` baseline.
- MSRV is Rust 1.85 for library targets (dev-dependencies such as `zerompk` may
  require newer toolchains).

## Required local checks before a PR

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-fail-fast
cargo test --no-default-features --no-fail-fast
for f in "" json toml msgpack schema serde formats; do
  cargo test --no-default-features ${f:+--features "$f"} --no-fail-fast
done
cargo +1.85.0 check --all-features --lib
cargo +1.85.0 check --no-default-features --lib
python3 scripts/api_snapshot.py --update   # when public API changes
python3 scripts/api_snapshot.py
cargo test --doc --all-features
cargo check --manifest-path fuzz/Cargo.toml --bins
python3 bench/check_regression.py --skip-eidata
```

Performance changes require a saved baseline, repeatable benchmark results and
allocation evidence (`docs/OPTIMIZATION_PLAN.md`, `bench/results/`).

## Maintainers and release cadence

- Maintainer: `fh_data` maintainers together with the FH architecture owner;
  changes to the public API or dependency baseline follow the ADR process
  (`docs/adr/`) and FastHIL dependency baseline synchronization.
- Releases are semantic versions (`0.3.0` current), tagged on clean `main`
  commits with the API snapshot and `CHANGELOG.md` updated; dependency pin and
  hashes are recorded in FastHIL `fh_docs/docs/DEPENDENCY_BASELINE.md` and
  `dependencies.lock.toml` after release.
- Bug fixes and compatible additions may ship in minor/patch releases; breaking
  changes require a major/minor decision per `docs/API_STABILITY.md`.
