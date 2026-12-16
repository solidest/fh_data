# Changelog

All notable changes to `fh_data` are documented here.

## Unreleased

### Added

- cargo-fuzz targets `format_json`, `format_toml`, `format_msgpack` with seed
  corpora; nightly workflow builds and runs all four fuzz targets and runs the
  cross-format `format_matrix` test under Miri.
- `tests/format_matrix.rs`: cross-format roundtrips (JSON/TOML/MessagePack),
  duplicate-key/depth/representability error consistency, scalar-root mapping,
  feature dependency assertions, and TOML datetime text mapping regression.

### Changed

- MSRV CI job checks library targets (`cargo check --all-features --lib` and
  `--no-default-features --lib`) on Rust 1.85; dev-dependencies such as
  `zerompk` require a newer toolchain and are outside the library MSRV.

### Performance

- FhBin array scalar fast path iterates the node slice without per-child bounds
  checks, and key-dictionary sampling exits immediately for keyless documents;
  `ints_100k` encode ratio vs EiData improved to **1.209×** (3-run median:
  fh 161.6 µs vs EiData 195.3 µs; previous committed baseline 0.881×).
- `Store::get_index` / `NodeView::get_index` use inlined `usize` traversal with a
  scalar-step fast path; core small-array random access improved from 1.825 ns
  to **1.604 ns** (~12%), EiData ratio 0.906× → **1.042×** (3-run median:
  fh 1.631 ns vs EiData 1.608 ns).

## 0.2.0 — 2026-12-16

### Added

- External format support APIs (PRD v2.3 FR-09 / AC-12), enabled by default via
  `default = ["formats"]` (`json`, `toml`, `msgpack`, `formats`):
  - JSON: `Doc::from_json`, `Doc::from_json_slice`, `Doc::from_json_owned`,
    `Doc::to_json_string`, `Doc::to_json_vec`, `Doc::write_json` — strict RFC 8259
    parser and compact deterministic writer; unescaped strings/keys borrow input.
  - TOML: `Doc::from_toml`, `Doc::to_toml_string` — root table mapping, array-of-tables
    output, `nan`/`inf`/`-inf`, datetime → normalized RFC 3339 `Text` (irreversible).
  - MessagePack: `Doc::from_msgpack`, `Doc::from_msgpack_owned`,
    `Doc::to_msgpack_vec`, `Doc::write_msgpack` — standard types, strict `str`/`bin`
    and map-key rules, zero-copy borrowed decode and buffer-moving owned decode,
    deterministic minimal-tag encoding.
- Error codes: `ErrorCode::{UnsupportedType, UnsupportedValue, InvalidKeyType,
  ValueOutOfRange, InvalidSyntax}` with documentation in `docs/ERROR_CODES.md`.
- Format adapter tests (`tests/format_json.rs`, `tests/format_toml.rs`,
  `tests/format_msgpack.rs`, `tests/format_fuzz.rs`) and independent format benchmark
  (`benches/formats_bench.rs` → `bench/results/formats_latest.json`, report in
  `docs/FORMAT_BENCHMARK_REPORT.md`).
- `key_borrowed` internal builder helper for zero-copy map keys; `rust-version = "1.85"`.

### Changed

- Default feature changed from `[]` to `["formats"]`; `default-features = false`
  still builds the core with zero third-party dependencies and unchanged core behavior.
- Documentation synchronized (`README.md`, `docs/DESIGN.md`, `docs/UPGRADE.md`,
  `docs/ERROR_CODES.md`, benchmark docs, CI feature matrix).

## 0.1.0 — 2026-12-16

### Added

- Core flat-DOM document tree library (`Doc`, `DocView`, `NodeView`, `DocMut`,
  `DocBuilder`, `Value`, `ObjectIndex`, `DecodeLimits`).
- FhBin version 2 compact binary format (single canonical format, deterministic
  encoding, zero-copy decoding, depth ≤ 128, `≤ 4 GiB` documents, little-endian only).
- `serde` optional interoperability, benchmarks, regression gate, Miri/fuzz setup.
