# Changelog

All notable changes to `fh_data` are documented here.

## 0.4.4 — 2026-12-18

### Fixed

- **Schema JSON mapping**: valid UTF-8 `Value::Text`, valid `TextBytes` and
  property/required keys keep ordinary JSON escaping (`~` unchanged).
  `Value::Bytes`, invalid-UTF-8 `TextBytes`, and non-finite `Dec` emit typed
  `$fh_data` marker objects (`bytes` / `text_bytes` / `dec`) so JSON Schema
  semantics match `value_eq`; non-UTF-8 keys use `x-fh-data-raw-*` extension
  fields or are explicitly rejected by new `Schema::try_to_json_schema()`
  with `InvalidUtf8`. Serialization writes directly into the output buffer
  without temporary Strings.
- **TOML pre-check**: effective content counts estimated decoded string bytes
  (so escape-heavy valid documents are not rejected) and an independent total
  source-length hard cap `max_alloc_bytes * 8 + 262_144` prevents comment/
  whitespace padding from bypassing parser-side mitigation. Both remain
  documented input-length mitigations, not hard parser-memory guarantees.
- **FhBin nested wide-object scratch**: reused slot tables use exact
  `reserve_exact` and check actual `capacity()*8` against `max_scratch_bytes`,
  preventing amortized Vec growth (e.g. 60 → 98 slots) from exceeding budget.
- **TOML Array-of-Tables spans**: always union `aot.span()` with all element
  table ranges via `toml_item_range`, covering appended subtables such as
  `[fruits.physical]`.
- **Schema wide-object performance**: validation and `apply_defaults` build
  `HashMap` indexes above 32 properties/members instead of O(m²) linear scans.
- **JSON scratch peak budget**: reserve peak now includes pending Node (16 B)
  and KeyRef (8 B for keys), caps new scratch capacity at half the remaining
  budget, and validates the reuse path; a 100-byte escaped root string is
  rejected early at `max_alloc_bytes = 215` and accepted at 216.
- Tests extended (`review_regressions` 19, `schema` 10) and docs synchronized.

## 0.4.3 — 2026-12-18

### Fixed

- **TOML array child spans**: array elements no longer inherit the parent
  array span (children receive `None` as `key_hint`); explicit inline tables
  and arrays use their own span, and `key_hint` is only a fallback when a
  node has no span (implicit dotted tables). Fixes `arr[0]` spans covering
  the whole array and array child ranges including `ports =` prefixes.
- **Schema JSON Schema injectivity**: `Schema::to_json_schema` applies the
  uniform injective `~0`/`~xx` byte encoding to all byte-path outputs
  (`Value::Text`, `TextBytes`, `Bytes`, property/required keys), so distinct
  byte sequences such as `~80` vs `[0x80]` and `~ff` vs `[0xff]` never collide.
  Docs/tests now describe the same convention.
- **JSON scratch peak budget**: `reserve_scratch` now accounts for retained
  scratch capacity plus the pending bytes copied into `aux`, and revalidates
  budgets even when reusing existing capacity (`need <= cap`), preventing peak
  allocations up to ~2× `max_alloc_bytes`.
- **TOML pre-parse heuristic**: the pre-parse ceiling is now based on
  effective source bytes (skipping whitespace/comments outside strings) and is
  documented as a heuristic input-length mitigation (`max_alloc_bytes + 4096`),
  not a hard parser-memory guarantee; comment-heavy documents are no longer
  rejected. A finite `max_alloc_bytes` plus an external input cap is documented
  for strict parser memory bounds.
- **Format `validate_unique` scratch budget**: JSON/TOML/MessagePack parsers
  pass remaining `max_alloc_bytes` into wide-object key-uniqueness validation
  and reject before allocating a `KeySet` beyond budget; `DocMemory::to_decode_limits`
  includes this worst-case scratch budget alongside wide-object and dictionary
  scratch.
- **Diff payload version**: `Diff::to_bytes` now emits `fh_data.diff.v2\0`
  instead of reusing `v1` with an incompatible lossless value payload.
- Documentation and schema/format regression tests updated for the uniform
  schema escaping convention and new limits; `tests/review_regressions.rs`
  extended to 18 tests.

## 0.4.2 — 2026-12-18

### Fixed

- **DocMut prepared depth**: empty `Value::Array`/`Value::Object` fast paths
  (`insert_prepared`, `set_prepared`, `set_path_prepared`) now enforce the
  128-container ancestor depth limit via `check_prepared_depth`, returning
  `DepthLimit` instead of producing an invalid depth-129 document.
- **Dictionary scratch budget**: decoding a `KEY_DICT` with >32 entries now
  checks `keys_bytes + keys.len() * size_of::<(u64, &[u8])>()` against
  `max_alloc_bytes` before allocating the dedup scratch, and
  `DocMemory::to_decode_limits` includes that worst-case dictionary scratch
  budget alongside the wide-object scratch budget.
- **JSON scratch limits**: `Parser::reserve_scratch` checks the remaining
  `max_alloc_bytes` budget (with `scratch.capacity()`) before each escaped
  chunk/char append and grows within budget via `reserve_exact`; unbounded
  escaped strings/keys now fail immediately with `LimitExceeded` instead of
  allocating megabytes first. `check_limits` accounts `scratch.capacity()`.
- **TOML parser memory guard**: `from_toml_with_limits` applies a cheap
  pre-parse input-byte ceiling `max_alloc_bytes * 2 + 4096` when
  `max_alloc_bytes` is finite (parsing is not incremental; documented that a
  finite `max_alloc_bytes` is required to bound parser memory), before
  `toml_edit::ImDocument::parse`, in addition to exact conversion-time
  node/key/aux limits.
- **Dotted inline-table spans**: `Value::InlineTable` conversion now
  synthesizes covering SourceMap ranges from member key/value spans
  (`toml_inline_range`/`toml_value_range`), fixing missing spans for
  `x = { a.b = 1 }`, nested dotted inline tables, and inline tables in arrays.
- **Diff byte serialization**: `Diff::to_bytes` now uses a lossless value
  encoding (raw Text/Bin bytes, sorted raw object keys with duplicates
  preserved, canonical numeric normalization) instead of writing a sentinel
  `0` when canonical encoding fails; distinct invalid-UTF-8 changes no longer
  collapse to identical bytes.
- **Duplicate keys in Patch/defaults**: `value_to_doc` recursively validates
  `Value::Object` key uniqueness (O(m log m) for wide objects) and returns
  `DuplicateKey`; `Patch::apply`/`validate` and `Schema::apply_defaults` can no
  longer produce documents that fail `validate()`/encoding.
- **Schema JSON Schema escaping**: valid UTF-8 `Value::Text`, property keys
  and required keys use ordinary JSON escaping (`~` unchanged); only raw byte
  values containing invalid UTF-8 use the documented lossless `~xx` extension
  (with `~0` inside such non-UTF-8 byte strings). *(Superseded in 0.4.3 by the
  uniform injective `~0`/`~xx` encoding for all byte-path outputs.)*

### Tests

- Extended `tests/review_regressions.rs` (14 tests total) and `tests/schema.rs`
  (9 tests) with regressions for every finding; added bounded JSON scratch
  allocation assertion in `tests/refactor_alloc.rs`.

## 0.4.1 — 2026-12-18

### Fixed

- `DocCursor::skip_children` now only clears the frame of a container just
  entered; calling it on a non-container Enter (or Leave) is a no-op, so parent
  siblings are no longer dropped.
- `DocMemory::to_decode_limits` includes the worst-case wide-object validation
  scratch budget `(key_count + key_count/2) × 8` bytes when `key_count > 32`;
  `decode_with_limits` derived from a document's own memory accounting accepts
  that document (including 40+ member wide objects).
- TOML `SourceMap`: root node span now covers the full source (`0..src.len()`)
  rather than toml_edit's empty `0..0`; implicit/dotted-key tables without a
  toml_edit span receive a synthesized covering range (member key/value spans
  plus parent key hint), so `span_by_path("a")` works for `a.b = 1`.
- Lossless JSON Pointer encoding for non-UTF-8 object keys: invalid bytes are
  emitted as `~xx` (literal `~` remains `~0`); `PathStack`, `Diagnostic` display,
  `Doc::pointer`, `diff`/`Patch` and merge conflict pointers all agree, so raw
  keys round-trip instead of being lossy U+FFFD replacements. Invalid escapes
  still return `InvalidPath`/`None`.
- `PathStack` equality (`PartialEq`/`Eq`) now compares only live segments
  (`as_slice()`), ignoring popped/cleared slots; `Diagnostic` equality follows.
- `Schema::apply_defaults` recursively applies nested defaults to newly inserted
  default values (e.g. `a` defaults to `{}` and `a.b` defaults to `5` yields
  `a.b = 5` whether `a` was absent or `{}`).
- `Schema::to_json_schema` always produces valid JSON: non-finite `Dec` enum
  values and bounds are deterministic strings (`"NaN"`, `"inf"`, `"-inf"`)
  instead of invalid literals/`null`; property/required keys and arbitrary-byte
  text use injective `~0`/`~xx` encoding rather than lossy UTF-8 replacement.
- `SourceMap` stores the source length; `line_col` returns `None` for offsets
  beyond `source_len()` or on UTF-8 continuation bytes (non-character
  boundaries). Added `SourceMap::source_len()`.

### Performance

- Wide-object `diff`/`value_eq`/`node_eq` and merge `mval_eq`/`merge_mval` no
  longer degrade to O(m²): diff sorts and merge-joins keys, merge builds a hash
  index for large products, and equality uses sorted comparisons above 32
  members. Added 2000-member diff/merge benchmark (`wide_objects`) to
  `refactor_bench` and `bench/check_regression.py`.
- Regression tests for all 10 review findings in `tests/review_regressions.rs`
  and `tests/schema.rs`; full feature matrix, Miri and benchmark gates pass.

## 0.4.0 — 2026-12-18

### Added

- **Text source maps**: `SourceMap`/`SourceSpan`/`LineCol` with sparser
  per-node spans, line-start and UTF-8 continuation tables; `Doc::from_json_with_source`,
  `from_json_slice_with_source`, `from_json_owned_with_source`,
  `from_toml_with_source`, `from_toml_slice_with_source`,
  `from_toml_owned_with_source`; lookups by node/JSON Pointer/dot path and
  byte offset; `SourceMap::memory_bytes`. Normal parse paths allocate nothing
  extra (`TRACK=false` monomorphization).
- **Structured diagnostics**: zero-allocation `Diagnostic` (`ErrorDetail`),
  fixed-capacity `PathStack`/`PathSegment`, `Doc::path_of`,
  `Doc::diagnose_error`; RFC 6901 pointer writing and allocation-free Display;
  `Error` remains lightweight `Copy`.
- **Shared `TraceContext` helpers**: 25-byte LE `encode`/`decode`, `LEN`,
  `from_raw`, `is_sampled`, hex field helpers (`trace_id_hex`, `span_id_hex`,
  `format_trace_id`, `format_span_id`), random ID helpers, `random_root`,
  `child`; layout matches `fh_rpc` PREAMBLE; `with_trace_context` kept
  compatible.
- **Merge / origins / diff / patch**: `merge`, `merge_with_origin`,
  `merge_with_strategy`, `merge_with_policy`, `MergeInput`, `Origin`,
  `OriginMap`, `Conflict`, `MergeStrategy`, `MergePolicy`, `ConflictAction`,
  `MergeResult`; deterministic semantic `diff` (`Diff`, `DiffEntry`, `DiffKind`,
  `to_bytes`), validated `Patch`/`PatchOp`, `apply_patch`, `Doc::diff`.
- **Canonical encoding and streaming digest**: `CANONICAL_PREFIX`
  (`fh_data.canonical.v1\0`), `CanonicalSink`, `write_canonical`,
  `write_canonical_node`, `canonical_bytes`, pure-Rust `Sha256`,
  `StableHasher`, `stable_hash`, `Doc::{canonical_bytes, stable_hash}`;
  specification and vectors in `docs/CANONICAL.md`.
- **Optional lightweight schema (`feature = "schema"`, zero third-party deps)**:
  `Schema`, `SchemaKind`, `validate_schema`, `JsonSchemaMapping`,
  `Schema::{validate, apply_defaults, to_json_schema}`; batch validation
  collects multiple `Diagnostic`s with path/source-map/type/code; feature off
  adds no code/dependencies.
- **Streaming access and memory accounting**: zero-allocation `DocCursor`
  (Enter/Leave, paths, skip children), `DocVisitor`/`walk_doc`/`walk_view`,
  `DocMemory`, `Doc::{memory_usage, logical_size}`,
  `DocView::{memory_usage, logical_size}`, `DocMemory::to_decode_limits` and
  `DecodeLimits::from_memory_usage`.
- **Benchmarks and docs**: `benches/refactor_bench.rs` /
  `bench/results/refactor_latest.json` (+ baseline) and refactor gate in
  `bench/check_regression.py`; `docs/REFACTOR_REPORT.md`, `docs/CANONICAL.md`,
  `docs/adr/0004-refactor-0.4.md`, `examples/refactor.rs`, expanded
  `docs/COOKBOOK.md`; new tests `refactor_source_diag`, `refactor_merge_diff`,
  `refactor_canonical`, `refactor_stream`, `refactor_alloc`, `trace_context`,
  and `schema` (feature-gated).

### Changed

- **Feature decoupling (DATA-R07)**: `formats` (`json`/`toml`/`msgpack`) no
  longer implicitly enables `serde`; `json` and `msgpack` have no third-party
  dependencies, `toml` uses `toml_edit` with only `parse`/`unbounded` features
  (no `serde`/`toml`), and `serde` is explicitly opt-in. Optional library
  dependencies are now only `serde` and `toml_edit`. Dependency closure for
  `formats` drops from 38 to 20 graph lines; probe binary 629,456 B → 611,568 B
  (~-2.8%). Format APIs/signatures and FhBin v2 bytes are unchanged.
- TOML parser migrated from `toml` 0.8 to `toml_edit` 0.22 `ImDocument` while
  preserving strict mapping/error behavior and adding source spans; format
  benchmark artifacts regenerated with 0.4.0 and gate passes.
- `docs/PRD.md` v2.5 (`FR-11`/`AC-14`), `docs/DESIGN.md` v1.5 (§5.3),
  `docs/UPGRADE.md`, `docs/ERROR_CODES.md`, `docs/API_STABILITY.md`,
  `docs/adr/README.md`, README and API snapshot updated for 0.4.0.

### Performance

- New refactor benchmark (Apple M5 Max, release single-thread, 7 samples
  median): 100,001-node streaming walk 134.1 M nodes/s with 0 allocations;
  streaming canonical SHA-256 0.324 GB/s with 0 allocations (one-shot buffer
  path 2 allocs); diff 84,026 entries/s / patch 4,104 docs/s for a 9,001-node
  doc; SourceMap JSON/TOML parse overhead ×2.14 / ×1.10 with complete spans.
  Existing core/MessagePack/format/tracing gates all pass unchanged.

### Notes

- DATA-R03 cross-repository de-duplication of `TraceContext` in `fh_rpc` is
  pending the parallel RPC-R02 change; DATA-R10 FH workspace integration is
  blocked in this environment (no `fh`/`fh_spec`/`fh_dev`/`fh_review`/`fh_fault`
  checkout). Evidence recorded in `docs/REFACTOR_REPORT.md`.

## 0.3.0 — 2026-12-18

### Added

- Public API snapshot lock: `api/fh_data.api` generated by
  `scripts/api_snapshot.py` (rustdoc JSON, stable sorted surface) with a CI
  check; policy documented in `docs/API_STABILITY.md` (UP-03).
- CI job `aarch64-linux` running the core/full test suites and clippy on
  little-endian aarch64 Linux (C-05 / UP-06 environment matrix).
- `tests/format_matrix.rs` asserts each of `json` / `toml` / `msgpack`
  activates the `serde` feature per PRD FR-09 (3). (Superseded in 0.4.0:
  formats no longer imply `serde`.)

- cargo-fuzz targets `format_json`, `format_toml`, `format_msgpack` with seed
  corpora; nightly workflow builds and runs all six fuzz targets and runs the
  cross-format `format_matrix` test under Miri.
- `tests/format_matrix.rs`: cross-format roundtrips (JSON/TOML/MessagePack),
  duplicate-key/depth/representability error consistency, scalar-root mapping,
  feature dependency assertions, and TOML datetime text mapping regression.

### Changed

- `Cargo.toml` repository metadata now points to
  `https://github.com/solidest/fh_data` instead of the `example.invalid`
  placeholder (manifest hash change; downstream dependency baseline pin/hash
  must be refreshed per ADR/CCB).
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

### Added (continued)

- Unified `tracing` fault-tracing baseline (FastHIL ARCHITECTURE §8.11 / ADR 0003):
  required `tracing = "0.1"` + `getrandom = "0.4"` dependencies (no subscriber
  bundled, no global subscriber init, no stdout/stderr logging); `trace`-level
  spans `fh_data.decode`/`encode`/`from_json`/`to_json`/`from_toml`/`to_toml`/
  `from_msgpack`/`to_msgpack` with `fh.trace_id`/`fh.span_id`/
  `fh.parent_span_id`/`fh.trace_flags` fields; error/warn events with
  `code`/`pos`/`operation`/`format`/`bytes`; public `TraceContext` +
  `with_trace_context` injection; no-subscriber fast path and <=1% overhead /
  no-allocation benchmark gate (`bench/tracing_overhead.py`,
  `bench/results/tracing_overhead.json`, `bench/check_regression.py`).
- External format resource limits: `Doc::from_json_with_limits`,
  `from_json_slice_with_limits`, `from_json_owned_with_limits`,
  `from_msgpack_with_limits`, `from_msgpack_owned_with_limits`,
  `from_toml_with_limits` reusing `DecodeLimits` (node/key/logical-byte
  budgets, `LimitExceeded`).
- Conformance tests (`tests/conformance_{json,toml,msgpack}.rs`), deterministic
  property/differential tests (`tests/property_roundtrip.rs`), allocation and
  writer error-path tests (`tests/format_alloc.rs`), TOML scanner tests
  (`tests/toml_scanner.rs`), error metadata tests (`tests/error_metadata.rs`),
  API contract/concurrency tests (`tests/contract.rs`), encoder boundary golden
  tests (`tests/encoder_boundaries.rs`), format limit tests
  (`tests/format_limits.rs`).
- Fuzz targets `fhbin_encode`, `docmut_edit`, format writer coverage, extra
  seeds; nightly workflow builds/runs all six targets and runs `format_matrix`
  under Miri.
- CI: cross-platform test job (Linux/macOS/Windows), coverage job with lcov
  artifact, fuzz build check, doc-test step; YAML step-name quoting fixes.
- Format benchmark regression gate: `bench/results/formats_baseline.json`
  checksum/throughput/allocation checks in `bench/check_regression.py`.
- Doctests and compile-fail contract examples for core and format APIs.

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
