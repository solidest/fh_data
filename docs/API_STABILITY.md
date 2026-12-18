# 公共 API 稳定性与快照锁定

本文件记录 `fh_data` 公共 API 的快照机制与冻结策略，对应 FastHIL 依赖基线
`docs/DEPENDENCY_BASELINE.md` 的 UP-03（公共 API 快照与版本冻结）。

## 1. 公共 API 快照

- 快照文件：[`api/fh_data.api`](../api/fh_data.api)，由 `scripts/api_snapshot.py`
  通过 rustdoc JSON 生成，按条目排序，只记录公共条目名称、类型、签名、字段/变体与
  重导出，不包含文档文本与源码位置。
- 生成 / 更新：

  ```bash
  python3 scripts/api_snapshot.py --update
  ```

- 校验（CI 门禁，`ci.yml` 的 `test` job）：

  ```bash
  python3 scripts/api_snapshot.py
  ```

  当公共 API 与快照不一致时返回非零退出码并列出增删条目。任何公共 API 变更
  必须与 `api/fh_data.api` 更新在同一提交中合入，并在 `CHANGELOG.md` 说明。

## 2. API 冻结策略

1. **快照即契约**：`api/fh_data.api` 是与下游（FastHIL 及各消费方）共享的公共 API
   基线；下游可按 pin commit 对应快照做契约比对。
2. **发布前冻结**：每个版本发布（打 tag）前须确认快照已更新并通过 CI；发布后的
   tag 对应快照不再修改。
3. **语义化版本**：1.0 之前，破坏性公共 API 变更须递增次版本号并在
   `CHANGELOG.md` 的 `Changed` / `Removed` 中明确列出；1.0 起遵循 SemVer
   （破坏性变更仅进入主版本）。
4. **下一版本目标**：0.3.0 起将公共 API 视为冻结基线；0.4.0 以兼容追加方式增加重构底座（见 §4），
   1.0 前继续采用 0.x 次版本策略，破坏性变更须走 ADR/评审流程并同步更新下游依赖基线
   （`DEPENDENCY_BASELINE.md` / `dependencies.lock.toml`）。
5. **不跟踪 `Cargo.lock`**：库本身不提交 `Cargo.lock`（作为库基线约定），传递依赖
   由消费方 workspace 的锁文件固化（见 UP-03）。

## 3. 0.3.0 公共 API 变更（tracing 基线）

- 新增公开项：`TraceContext { trace_id: u128, span_id: u64, trace_flags: u8 }`、`TraceContext::new`、`with_trace_context`。
- 无删除或签名修改；`Doc`/`Error`/FhBin/格式 API 保持兼容。
- 默认依赖新增 `tracing = "0.1"`、`getrandom = "0.4"`（必需基础依赖，不通过 feature 关闭）；`default-features = false` 仍可裁剪格式与 `serde` 依赖。
- 公共 API 快照已随 0.3.0 重新生成，详见 `api/fh_data.api` 与 `CHANGELOG.md`。

## 4. 0.4.0 公共 API 变更（重构底座）

0.4.0 保留 0.3.0 全部公共项与签名（除文档声明外无删除/改名），以追加方式新增：

- **源位置与诊断**：`SourceMap`、`SourceSpan`、`LineCol`、`Diagnostic`（别名 `ErrorDetail`）、`PathSegment`、`PathStack`；`Doc` 新增 `path_of`、`diagnose_error`、`from_{json,toml}[_slice|_owned]_with_source`（格式 feature 门控）；`SourceMap::{span, span_for_node, span_by_pointer, span_by_path, line_col, memory_bytes, len, is_empty, empty}`。
- **合并/来源/diff/patch**：`MergeInput`、`Origin`、`OriginMap`、`Conflict`、`ConflictAction`、`MergeStrategy`、`MergePolicy`、`MergeResult`、`merge`、`merge_with_origin`、`merge_with_strategy`、`merge_with_policy`；`DiffKind`、`DiffEntry`、`Diff`、`Patch`、`PatchOp`、`diff`、`apply_patch`、`Doc::diff`。
- **规范化摘要**：`CANONICAL_PREFIX`、`CanonicalSink`、`write_canonical`、`write_canonical_node`、`canonical_bytes`、`Sha256`、`StableHasher`、`stable_hash`、`Doc::{canonical_bytes, stable_hash}`。
- **可选 Schema（feature `"schema"`）**：`schema` 模块（`Schema`、`SchemaKind`、`validate_schema`、`JsonSchemaMapping`）及根重导出；关闭 feature 时不存在。
- **流式访问与内存核算**：`DocCursor`、`CursorItem`、`CursorEvent`、`DocVisitor`、`VisitControl`、`walk_doc`、`walk_view`、`DocMemory`、`Doc::{memory_usage, logical_size}`、`DocView::{memory_usage, logical_size}`、`DecodeLimits::from_memory_usage`、`DocMemory::to_decode_limits`。
- **共享 TraceContext helper**：`TraceContext::{LEN, WIRE_LEN, from_raw, is_sampled, encode, decode, trace_id_hex, span_id_hex, child, random_root}`、`format_trace_id`、`format_span_id`、`random_trace_id`、`random_span_id`；`with_trace_context` 兼容保留。
- **Feature 行为变更（记录于 CHANGELOG/ADR 0004）**：`json`/`toml`/`msgpack`/`formats` 不再传递启用 `serde`；新增可选 `schema` feature；库可选依赖仅 `serde`/`toml_edit`。`serde` 用户需显式启用 `features = ["serde"]`。
- 公共 API 快照已随 0.4.0 重新生成，详见 `api/fh_data.api`、`docs/REFACTOR_REPORT.md` 与 `CHANGELOG.md`；`docs/CANONICAL.md` 冻结规范化字节规范 v1。

## 5. 0.4.1 公共 API 变更（评审修复补丁）

- 新增 `SourceMap::source_len()`（只读源码长度）。
- 行为修复（无签名变更）：非 UTF-8 键 pointer 使用无损 `~xx` 编码；`PathStack` 相等只比较有效段；`SourceMap::line_col` 越界/非字符边界返回 `None`；`DocMemory::to_decode_limits` 计入宽对象 scratch 预算；`DocCursor::skip_children` 对标量 no-op；`Schema` 嵌套默认递归与 JSON Schema 输出合法化；宽对象 diff/merge 消除 O(m²)。公共 API 快照同步更新。

## 6. 0.4.2 评审修复补丁

- 无公共 API 签名变更（公共 API 快照保持不变）。
- 行为修复：DocMut prepared 空容器路径执行 128 层深度检查；解码字典去重 scratch 与 `to_decode_limits` 预算对齐；JSON 转义 scratch 追加前限额并计入容量；TOML 有限 `max_alloc_bytes` 下增加解析前输入字节上限；TOML 点号隐式内联表合成 SourceMap 区间；`Diff::to_bytes` 使用任意原始字节无损编码；Patch/apply_defaults 拒绝重复对象键（`DuplicateKey`）；Schema JSON Schema 仅对非法 UTF-8 原始字节使用 `~xx` 扩展，合法 UTF-8 文本/键普通转义（0.4.3 起统一为所有字节路径 `~0`/`~xx` 单射编码）。

## 7. 0.4.3 评审修复补丁

- 无公共 API 签名变更。
- 行为修复：TOML 数组子项 span 不再继承父数组跨度（key_hint 仅作为缺失自身 span 时的回退）；Schema JSON Schema 所有字节路径统一 `~0`/`~xx` 单射编码；JSON scratch 预算计入待复制 aux 字节与保留容量；TOML 预检查改为跳过注释/空白的有效字节启发式上限并文档化非硬保证；JSON/TOML/MessagePack `validate_unique` KeySet scratch 纳入 `max_alloc_bytes`（`DocMemory::to_decode_limits` 同步计入）；`Diff::to_bytes` 前缀升级为 `fh_data.diff.v2\0`。

## 8. 0.4.4 评审修复补丁

- 新增 `Schema::try_to_json_schema(&self) -> Result<String>`（`schema` feature）：对非 UTF-8 属性/required 键显式返回 `InvalidUtf8`；`to_json_schema` 保持 `String` 并在合法 UTF-8 文本/键上使用普通 JSON 转义，非 UTF-8 键进入 `x-fh-data-raw-*` 扩展字段。
- 行为修复：Schema JSON 枚举对 Bytes/非法 TextBytes/非有限 Dec 使用类型标记对象，与文本/数值区分；TOML 预检查按估算解码字符串字节计有效内容并保留源码总长度硬上限；FhBin 嵌套宽对象 scratch 按 `capacity()` 精确记账；TOML Array-of-Tables span 联合所有子表范围；Schema 宽对象校验/apply_defaults 使用索引；JSON scratch 峰值计入待追加 Node/KeyRef；write_json 直接流式写入 out。

## 9. 变更检查清单

- [ ] `python3 scripts/api_snapshot.py --update` 更新 `api/fh_data.api`
- [ ] `python3 scripts/api_snapshot.py` 通过
- [ ] 公共 API 变更已在 `CHANGELOG.md` 记录
- [ ] 破坏性变更已更新版本号 / ADR，并通知下游更新 pin 与基线哈希
