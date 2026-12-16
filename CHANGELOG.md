# Changelog

All notable changes to `fh_data` are documented here.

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
