# fh_data 0.4.0 重构实施与验收报告

| 项 | 内容 |
|---|---|
| 依据 | `fh_docs/docs/remediation/REFACTOR_fh_data.md`（DATA-R01～R10） |
| 版本 | `fh_data` 0.4.0（兼容追加 0.3.0 公共 API；次版本） |
| 日期 | 2026-12-18 |
| 设计决策 | [ADR 0004](adr/0004-refactor-0.4.md) |
| 规范 | [CANONICAL.md](CANONICAL.md) |
| 基准 | `bench/results/refactor_latest.json`（基线 `refactor_baseline.json`）、`bench/results/formats_latest.json`、`bench/check_regression.py` |

## 1. 任务完成状态

| 编号 | 任务 | 状态 | 主要交付与证据 |
|---|---|---|---|
| DATA-R01 | SourceMap | 已完成 | `src/source.rs`；JSON/TOML `<TRACK>` 解析与 `from_{json,toml}[_slice\|_owned]_with_source`；`tests/refactor_source_diag.rs`、`tests/refactor_alloc.rs`；基准 `source_map.*` |
| DATA-R02 | 结构化诊断 | 已完成 | `src/diagnostic.rs`（`Diagnostic`/`ErrorDetail`、`PathStack`、`Doc::path_of`/`diagnose_error`、零分配 Display）；`tests/refactor_source_diag.rs`、`tests/refactor_alloc.rs`、`tests/schema.rs` |
| DATA-R03 | 共享 `TraceContext` | fh_data 侧完成；跨仓库采用待 RPC-R02 | 25 字节 `encode`/`decode`、`LEN`、hex 字段、随机 ID/字段 helper、`child`/`random_root`/`FromRaw`；`tests/trace_context.rs`、`tests/tracing_contract.rs`；与 `fh_rpc/src/proto/preamble.rs` 布局一致；`fh_rpc` 侧去重由并行 RPC-R02 合入 |
| DATA-R04 | 合并/来源/diff/patch | 已完成 | `src/merge.rs`、`src/diff.rs`、`src/diag_path.rs`；`tests/refactor_merge_diff.rs`（含来源 span、策略、伪随机 diff↔patch 往返）；基准 `diff_patch.*` |
| DATA-R05 | 规范化哈希与流式摘要 | 已完成 | `src/canonical.rs`、`docs/CANONICAL.md`（规范+向量）；`tests/refactor_canonical.rs`（SHA-256 标准向量、字节向量、0/NaN 规则、键序/格式一致、100k 流式）；基准 `stable_hash_streaming.*` |
| DATA-R06 | 轻量 Schema/批量校验（可选） | 已完成 | `src/schema.rs`（feature `schema`，零第三方依赖）；`tests/schema.rs`（7 项：类型/范围/枚举/必填/默认/数组长度/路径/批量错误/Multi-error+SourceMap/JSON Schema 映射/伪随机） |
| DATA-R07 | 格式与 serde 解耦 | 已完成 | `Cargo.toml` features 重组；TOML 解析迁移 `toml_edit`（`parse`/`unbounded`，无 serde 依赖）；依赖闭包 38→20 行；全 feature 矩阵与格式基准回归通过；ADR 0004 §2.7 |
| DATA-R08 | 流式访问与内存核算 | 已完成 | `src/stream.rs`（`DocCursor`、`DocVisitor`/`walk_doc`、`DocMemory`、`Doc::memory_usage`/`logical_size`、`DecodeLimits` 映射）；`tests/refactor_stream.rs`、`tests/refactor_alloc.rs`；10 万节点零分配遍历基准 |
| DATA-R09 | API 稳定化与发布 | 已完成 | 版本 0.4.0；`api/fh_data.api` 重新生成；`API_STABILITY.md`、`CHANGELOG.md`、`COOKBOOK.md`、`examples/refactor.rs`、本报告/ADR/规范；tag `v0.4.0`（发布流程） |
| DATA-R10 | FH 侧适配与集成验收 | 阻塞（外部工作区缺失） | 当前环境仅有 `fh_data`/`fh_docs`/`fh_rpc` 三个仓库，无 `fh` workspace 及 `fh_spec`/`fh_dev`/`fh_review`/`fh_fault`；已在 `fh_docs` 状态表记录阻塞与复现命令，待 FH workspace 就绪后按本报告 §4 接入 |

## 2. 功能与语义证据

### 2.1 SourceMap / 诊断

- 稀疏 `(node_id, byte_start, byte_end)` 表 + 行起点表 + UTF-8 续字节表；行列一基、
  列按 Unicode 标量计数、终点开区间；不保存源文本副本。
- JSON / TOML 的多行、嵌套对象/数组、多字节 UTF-8、转义字符与行列区间测试通过；
  随机畸形文本输入不 panic；非 source 解析（`TRACK=false`）分配与旧路径保持一致。
- 二进制格式（FhBin/MessagePack）无文本行列概念，位置以 `Error::position` 字节偏移
  或 `Doc::path_of` 节点路径提供；见 `docs/ERROR_CODES.md` §结构化诊断。
- 结构化诊断 `Display` 直接写 formatter，`path_of`/`diagnose_error`/`PathStack`
  在 `tests/refactor_alloc.rs` 验证零堆分配。

### 2.2 merge / diff / patch

- `merge_with_origin` 保留每个值的最深叶来源（文档 ID + SourceMap span）；合并对象
  递归、数组原子（`AppendArrays` 追加）；冲突报告含 pointer、双方 Origin（含
  `byte_start/end` 与 `line/column`）与双方 `ValueTag`；内置策略与自定义闭包 hook 均
  有测试。
- `diff` 对对象按原始键字节排序（成员顺序无关）、数组按下标；同输入 `to_bytes()`
  字节级确定；数组移除按降序输出，使顺序 patch 始终下标有效。
- `Patch` 的 `Add/Remove/Replace` 均校验期望旧值与指针语法；错误路径返回
  `InvalidPath`/`KeyNotFound`/`KeyExists`/`IndexOutOfBounds`/`TypeMismatch`/
  `InvalidOperation` 且不修改输入。伪随机 120 组文档 diff→validate→apply 往返等值。

### 2.3 规范化与流式摘要

- 规范 v1 前缀 `fh_data.canonical.v1\0`；tag、`u32` 小端长度、对象键原始字节排序、
  `Dec` NaN/±0 规范化、Text/Bin 域分离；完整向量见 `docs/CANONICAL.md`。
- 标准 SHA-256 向量（含 1,000,000×`a`）测试通过；`write_canonical` 与 `canonical_bytes`
  一致；`StableHasher::write_doc` 摘要与 `stable_hash` 一致；100k 节点根数组流式
  摘要零分配（一次 `write_doc` 0 次分配/0 字节），一次性 `canonical_bytes` 需要
  输出缓冲（2 次分配/2,400,120 字节）。

### 2.4 Schema（可选 feature）

- `SchemaKind` 覆盖 Any/Null/Bool/Int/Dec/Text/Bin/Enum/Array/Object 与范围、长度、
  必填、额外属性、默认值；`validate`/`validate_schema` 单次收集全部错误并在
  SourceMap 可用时附带字节与行列；`apply_defaults` 递归补齐缺失属性；`JsonSchemaMapping`
  扩展点与 `Schema::to_json_schema`；`tests/schema.rs` 含嵌套复杂配置批量错误与
  200 轮伪随机模糊验证。
- `schema` 关闭时模块不编译、不导出、无新增依赖（依赖闭包与核心一致）。

### 2.5 流式访问与内存核算

- `DocCursor` 使用固定 129 层帧栈与固定 128 段 `PathStack`，按扁平子树长度 O(1)
  前进；`Enter`/`Leave` 事件、`SkipChildren`/`Stop` 语义测试通过；对象与数组路径
  pointer 与 `Doc::pointer` 一致。
- `DocMemory` 明确字段口径：`logical_size` = 键字节 + Text + Bin + 标量负载
  （Null 0、Bool 1、Int/Dec 8、容器 0）；`node_storage_bytes = node_count × 16`；
  `key_table_bytes = key_count × 8`；`total_bytes = node_storage + key_table +
  primary + aux`；`to_decode_limits`/`DecodeLimits::from_memory_usage` 映射
  `max_nodes/max_keys/max_alloc_bytes`，用派生限制解码同规模文档测试通过。

## 3. 基准与门禁（0.4.0）

### 3.1 重构能力基准（`cargo bench --bench refactor_bench`）

| 指标 | 结果 | 判定 |
|---|---|---|
| JSON SourceMap 覆盖 | 13,503/13,503 节点；span 表 287,752 B（1.83× 源字节） | 完整；有界 |
| JSON 解析耗时（带/不带 SourceMap） | 425.9 µs vs 198.9 µs（×2.141） | 门禁 ≤×6.0 |
| TOML SourceMap 覆盖 | 8,402/8,402 节点；247,336 B（2.31× 源字节） | 完整；有界 |
| TOML 解析耗时（带/不带 SourceMap） | 2.008 ms vs 1.829 ms（×1.098） | 门禁 ≤×6.0 |
| diff（9,001 节点、215 条目） | 2.559 ms；84,026 entries/s；11,151 次分配 | 确定性；往返等值 |
| patch 应用 | 243.7 µs；4,104 docs/s | 往返等值 |
| 流式稳定哈希（100,001 节点） | 2.777 ms；0.324 GB/s；0 分配；摘要与一次性一致 | 零分配门禁 |
| 一次性 canonical bytes | 2 次分配；2,400,120 B | 允许输出缓冲 |
| 流式遍历（100,001 节点） | 0.746 ms；134.1 M nodes/s；0 分配 | 零分配门禁 |
| DocCursor 遍历 | 100,001 Enter；0 分配 | 完整 |
| 内存核算 | 0 分配；logical=800,000；node_storage=1,600,016；limits 映射一致 | 门禁通过 |

以上结果与门禁规则（SourceMap 覆盖率/开销 ≤6×/内存 ≤64B 每节点且 ≤4×源字节；
diff/patch/hash/walk 相对 `refactor_baseline.json` 吞吐退化 ≤35%；流式遍历与摘要
0 分配；`pass=true`）已写入 `bench/check_regression.py`，本机运行通过。

### 3.2 格式解析解耦后的格式基准

`cargo bench --bench formats_bench` 已用 0.4.0（`toml_edit 0.22.27`，无 `toml`/serde
依赖）重新生成 `bench/results/formats_latest.json`；固定语料校验和/吞吐/分配数
对比 `formats_baseline.json` 门禁通过。TOML 解析分配数在 5 个语料上均下降
（如 `array_dense` 8,816→8,804、`object_dense` 3,680→2,164、`small_doc` 49→32），
吞吐 0.028–0.248 GB/s 解析、0.205–0.668 GB/s 生成；JSON/MessagePack 无回归
（全部在门禁 30% 容差内）。详细逐语料数据见 `docs/FORMAT_BENCHMARK_REPORT.md` 与
`formats_latest.json`。

### 3.3 依赖与构建面改进

- `cargo tree --no-default-features --features formats -e normal --prefix none`
  行数：0.3.0 为 38，0.4.0 为 20（`serde`、`serde_json`、`rmp-serde`、`toml` 及
  其传递依赖移出）；`json`/`msgpack`/`schema` 单独启用不引入任何第三方格式依赖；
  `toml` 仅引入 `toml_edit` 最小解析特性（无 serde）；`--no-default-features`
  仅保留 `tracing`/`getrandom` 必需基线闭包。
- 同机同 probe crate（调用 JSON/TOML 导入导出，release/lto=thin/strip）测量
  （同一缓存环境，单次参考值）：旧 0.3.0 依赖树/新 0.4.0 依赖树的二进制大小
  629,456 B → 611,568 B（约 -2.8%）；缓存命中下构建墙钟 5.26 s vs 5.29 s（构建
  时间基本相同；依赖清单与传递依赖明显减少）。测量为参考值，不作为 CI 时间门禁。

### 3.4 既有基准门禁

- `python3 bench/tracing_overhead.py` 生成 `bench/results/tracing_overhead.json`
  后，`python3 bench/check_regression.py --skip-eidata` 通过：PRD 6.2/6.3、格式
  基准、tracing ≤1% 开销/分配门禁、重构基准门禁全部通过。
- 核心 FhBin v2 字节格式、编解码路径与 PRD 性能目标未改变。

## 4. 验证命令与结果

全部在仓库根目录执行（2026-12-18）：

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-fail-fast                                    # 默认 formats（不含 serde）
cargo test --no-default-features --no-fail-fast
for f in json toml msgpack schema serde formats; do
  cargo test --no-default-features --features "$f" --no-fail-fast
done
cargo test --no-default-features --features json,toml --no-fail-fast
cargo test --no-default-features --features json,msgpack --no-fail-fast
cargo test --no-default-features --features toml,msgpack --no-fail-fast
cargo test --no-default-features --features schema,serde --no-fail-fast
cargo test --all-features --no-fail-fast
cargo test --release --no-default-features --no-fail-fast
cargo test --doc --all-features
cargo doc --no-deps --all-features
python3 scripts/api_snapshot.py --check
cargo bench --bench refactor_bench
cargo bench --bench formats_bench
python3 bench/tracing_overhead.py
python3 bench/check_regression.py --skip-eidata
```

结果：上述测试/检查通过（新增测试套件：`refactor_source_diag` 6、`refactor_merge_diff`
9、`refactor_canonical` 6、`refactor_stream` 5、`refactor_alloc` 5、`trace_context` 3、
`schema` 7（feature 开启）；既有 37 个测试二进制在全部 feature 组合下无回归）。
MSRV 1.85 检查与 Miri/fuzz smoke 见发布前执行记录；`fuzz_smoke` 与新增伪随机用例
覆盖畸形文本/文档输入不 panic。

## 5. 已知限制与后续

1. **DATA-R03 跨仓库去重**：`fh_data::TraceContext` 已提供唯一布局与完整 helper，
   `fh_rpc` 当前工作树处于并行整改中（RPC-R02 未并入）；待其合入后删除
   `fh_rpc/src/trace.rs` 中重复的生成/格式化实现或改为适配层。
2. **DATA-R10 FH 侧集成**：环境缺失 `fh`/`fh_spec`/`fh_dev`/`fh_review`/`fh_fault`
   仓库，无法执行 `fh check` 诊断位置、审核包摘要与 `verify_dependencies.sh --build`
   全 workspace 验证；`fh_data` 侧已提供 `SourceMap`/`Diagnostic`/`merge`/`diff`/
   `stable_hash`/`schema` 与示例，待 workspace 就绪后接入。
3. **性能后续空间**：规范化 SHA-256 为纯安全标量实现（0.32 GB/s 量级）；如未来需要
   更高吞吐可提供外部 hasher/`CanonicalSink` 或可选加速实现，但不改变规范字节。
4. **`DecodeLimits::from_memory_usage` 语义**：映射为解码节点/键表预算（不含输入
   缓冲）；调用方若需限制总内存应额外按输入字节设置策略。

## 7. 0.4.2 第二轮评审问题修复

0.4.2 修复代码评审指出的 8 项问题（详见 CHANGELOG）：

1. `DocMut` prepared 空容器路径执行 128 层深度检查（测试 `docmut_prepared_empty_containers_respect_depth_limit`）。
2. FhBin 字典去重 scratch 分配前预算检查，并纳入 `to_decode_limits`（测试 `dictionary_scratch_is_bounded_and_counted_in_derived_limits`）。
3. JSON 转义 scratch 追加前限额、容量计账（测试 `json_scratch_is_bounded_during_escaped_string_and_key_parsing` + 分配断言 `json_limit_bounds_scratch_allocation`）。
4. TOML 有限 `max_alloc_bytes` 下解析前字节上限预检查并文档化非增量限制（测试 `toml_limits_reject_oversized_input_before_parsing`）。
5. TOML 点号隐式内联表 SourceMap 区间合成（测试 `toml_dotted_inline_tables_have_source_spans`）。
6. `Diff::to_bytes` 无损字节编码（测试 `diff_to_bytes_preserves_raw_bytes_and_duplicate_keys`）。
7. `Patch`/`apply_defaults` 重复对象键返回 `DuplicateKey`（测试 `patch_and_defaults_reject_duplicate_object_keys`）。
8. `Schema::to_json_schema` 合法 UTF-8 文本/键保持普通转义，仅非法 UTF-8 字节用 `~xx`（测试 `json_schema_output_is_valid_json_for_special_values_and_raw_keys` 更新；0.4.3 进一步统一为所有字节路径 `~0`/`~xx` 单射编码）。

## 8. 0.4.3 第三轮评审问题修复

1. TOML 数组子项不再继承父数组 span；`key_hint` 仅在节点自身 span 缺失时作为回退（显式内联表/数组不扩大区间），新增数组元素 span 回归测试。
2. `Schema::to_json_schema` 所有字节路径（Text/TextBytes/Bytes/属性键/required）统一 `~0`/`~xx` 单射编码，修复 `~80` / `[0x80]`、`~ff` / `[0xff]` 等碰撞；文档与测试同步。
3. JSON `reserve_scratch` 预算计入保留容量与待复制 aux 字节，`need <= cap` 分支同样校验；新增 50 KB 峰值预算测试。
4. TOML 预检查改为跳过字符串外注释/空白的有效字节启发式上限 `max_alloc_bytes + 4096`，不再误拒大量注释/空白文档；注释与 API 文档明确指出其非解析器内存硬上限。
5. JSON/TOML/MessagePack 宽对象 `validate_unique` KeySet scratch 通过剩余 `max_alloc_bytes` 预算约束；`DocMemory::to_decode_limits` 同步计入，新增三格式宽对象预算回归测试。
6. `Diff::to_bytes` 前缀升级为 `fh_data.diff.v2\0`，明确与旧 canonical 载荷不兼容；设计/ADR/错误码文档同步。
7. Schema 转义文档、ADR 与测试断言统一更新为单射 `~0`/`~xx` 约定。

## 9. 0.4.4 第四轮评审问题修复

1. Schema JSON 对合法 UTF-8 文本/键保持普通 JSON 转义（`~` 不改写）；`Value::Bytes`/非法 `TextBytes`/非有限 `Dec` 使用 `$fh_data` 类型标记对象，非 UTF-8 属性键进入 `x-fh-data-raw-*` 扩展并由 `try_to_json_schema` 显式拒绝（`InvalidUtf8`）。
2. TOML 有效内容启发式按估算解码字符串字节计数（`\uXXXX` 等转义按解码长度），转义密集合法文档不再误拒。
3. TOML 保留独立源码总长度硬上限 `max_alloc_bytes * 8 + 262_144`，防止注释/空白填充绕过解析期缓解。
4. FhBin 嵌套宽对象校验 `slots` 使用 `reserve_exact` 并按 `capacity()*8` 预算检查，避免 Vec 摊销扩容超预算。
5. TOML Array-of-Tables span 始终联合 `toml_item_range` 所有元素/子表范围，覆盖 `[fruits.physical]` 等追加子表。
6. Schema JSON 枚举区分 Bytes/非法 TextBytes/非有限 Dec 与 Text/数值类型，语义与 `value_eq` 一致。
7. Schema 宽对象校验与 `apply_defaults` 使用 `HashMap` 索引（>32 成员/属性），消除 O(m²)。
8. `write_json_bytes`/`write_json_schema` 改为直接流式写入输出，避免每个字符串的临时 String 分配。
9. JSON `reserve_scratch` 峰值计入待追加 Node(16B)/KeyRef(8B) 并将 capacity 上限设为剩余预算一半；100 字节转义根字符串在 215 预算下提前拒绝、216 下通过。
10. 文档与测试同步；`tests/review_regressions.rs` 增至 19 项、`tests/schema.rs` 10 项。

*报告结束。*

## 6. 0.4.1 评审问题修复记录

0.4.1 修复代码评审指出的 10 项问题，全部有回归测试与基准：

| 评审问题 | 修复 | 测试/基准 |
|---|---|---|
| 标量 SkipChildren 截断父遍历 | `DocCursor` 记录当前容器栈帧，标量/Leave 上 `skip_children` no-op | `tests/review_regressions.rs::skip_children_on_scalar_is_noop_and_does_not_truncate_parent` |
| 推导解码限制拒绝源文档 | `to_decode_limits` 计入宽对象 scratch `(key_count + key_count/2)×8` | `review_regressions::memory_derived_decode_limits_allow_wide_object_scratch` |
| TOML 隐式表无区间 | `toml_table_range` 递归合成成员+键区间并合并父 key hint | `review_regressions::toml_root_and_implicit_table_spans_cover_members` |
| TOML 根 span 为 0..0 | 根节点固定使用完整源码区间 | 同上 |
| 非 UTF-8 键 pointer 有损 | 以 `~xx` 无损编码（`~` 始终 `~0`），`Doc::pointer`/diff/patch/merge 全链路一致 | `review_regressions::non_utf8_keys_are_lossless_in_pointers_diff_patch_and_merge` |
| PathStack 相等含残留槽位 | 手写 `PartialEq`/`Eq` 仅比较 `as_slice()`，并在 pop 时清槽 | `review_regressions::path_stack_equality_ignores_popped_and_cleared_slots` |
| Schema 默认值未递归 | 插入默认值后递归 `apply_defaults_value` | `tests/schema.rs::apply_defaults_recurses_into_inserted_objects` |
| 宽对象 diff/merge O(m²) | 排序 merge-join / HashMap 索引 / >32 成员排序相等 | `review_regressions::wide_object_diff_and_merge_are_correct_and_not_quadratic`；`refactor_bench` `wide_objects`（2,000 成员） |
| Schema JSON Schema 非法/有损 | 非有限 Dec 输出确定字符串；键/字节 `~0`/`~xx` 无损编码；`serde_json` 解析验证 | `tests/schema.rs::json_schema_output_is_valid_json_for_special_values_and_raw_keys` |
| SourceMap::line_col 越界伪造 | 保存 `source_len`；越界或续字节偏移返回 `None`；新增 `source_len()` | `review_regressions::source_map_length_and_multibyte_boundary_rules` |

宽对象基准（0.4.1，2,000 成员）：diff 约 37.1 M members/s（2 条变更、54 µs），merge 约 4,609 objects/s（2,000 冲突、217 µs），diff 往返与来源/顺序检查通过；结果写入 `bench/results/refactor_latest.json` 并同步基线。

