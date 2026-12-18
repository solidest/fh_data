# ADR 0004: 0.4.0 通用文档/诊断/摘要底座重构

| 项 | 内容 |
|---|---|
| 状态 | 已接受并实现（0.4.0） |
| 日期 | 2026-12-18 |
| 关联 | `docs/remediation/REFACTOR_fh_data.md` DATA-R01～R10、ADR 0003、`docs/CANONICAL.md`、`docs/REFACTOR_REPORT.md` |

## 1. 背景

FastHIL 的 `fh_spec`/`fh_dev`/`fh_review`/`fh_fault` 等上层模块长期需要重复手写
文本配置定位、结构化诊断、多文档合并冲突、diff/patch、内容摘要与批量校验等
胶水逻辑。0.4.0 将这些通用原语下沉到 `fh_data`，保持库的领域中立，不引入 FH
信号表、作业、审核 Finding 等领域语义。

## 2. 决策

### 2.1 文本源位置映射（DATA-R01）

- 新增 `SourceMap`（按 `NodeId` 稀疏排序的 span 表 + 行起点表 + UTF-8 续字节偏移表）
  与 `SourceSpan`/`LineCol`。不复制源文本；行/列为一基，列按 Unicode 标量计数；
  区间起点闭、终点开。查找为 `O(log n)` 二分。
- JSON/TOML 解析器参数化 `TRACK: bool`：普通路径实例化 `<false>`，保持原分配与
  热路径行为；`from_json_with_source` / `from_json_slice_with_source` /
  `from_json_owned_with_source` 与 `from_toml_with_source` /
  `from_toml_slice_with_source` / `from_toml_owned_with_source` 返回 `(Doc, SourceMap)`。
- 提供 `span(node_id)`、`span_by_pointer`、`span_by_path`、`line_col` 与
  `memory_bytes()` 有界内存估算。二进制格式（FhBin / MessagePack）无文本行列语义，
  仅通过 `Doc::path_of` / `Error::position` 表示字节/节点位置。

### 2.2 结构化诊断（DATA-R02）

- `Error` 保持 `Copy`、轻量、无堆分配与既有 `Result` 语义不变。
- 新增零分配 `Diagnostic<'a>`（别名 `ErrorDetail<'a>`）与固定容量 128 级
  `PathStack<'a>`（`PathSegment::{Key(&[u8]), Index(u32)}`）：携带 `ErrorCode`、
  RFC 6901 路径、期望/实际 `ValueTag`、可选字节区间与 `LineCol` 起止。
- `Doc::path_of(node_id)` 与 `Doc::diagnose_error(err, source_map)` 提供从
  `Error`/节点到结构化诊断的桥接；`Display` 直接写入 `Formatter`，不分配堆内存。
- 上层校验器可通过 `Diagnostic::with_path/with_types/with_byte_range/with_line_col`
  或 `diagnose_error` 生成诊断；`Error` 码表见 `docs/ERROR_CODES.md`。

### 2.3 共享 `TraceContext`（DATA-R03）

- `TraceContext` 扩展为共享轻量类型的完整适配层：25 字节小端线格式
  `encode`/`decode`（`trace_id: u128` LE + `span_id: u64` LE + `trace_flags: u8`）、
  `LEN`/`WIRE_LEN`、`from_raw`、`is_sampled`、`trace_id_hex`/`span_id_hex`、
  `format_trace_id`/`format_span_id`、`random_trace_id`/`random_span_id`、
  `random_root`、`child`。`with_trace_context` 与既有 Span 行为保持兼容。
- 与 `fh_rpc` 的线协议实现（`fh_rpc/src/proto/preamble.rs` 25 字节布局）一致，
  测试向量由 `tests/trace_context.rs` 锁定。`fh_rpc` 侧 RPC-R02 共享化改造待其
  并行整改合入后采用本类型/适配层（`fh_rpc` 已依赖 `fh_data`，依赖方向无环）。
- 本 ADR 记录 `fh_data` 侧完成与单一布局来源；跨仓库重复实现删除由 RPC-R02 收尾。

### 2.4 多文档合并 / 来源 / diff & patch（DATA-R04）

- `MergeInput { id, doc, source_map }`、`Origin { doc_id, span }`、`OriginMap` 按
  最终文档节点/指针/路径查询值来源（含 `SourceSpan` 行列）。
- 合并策略：`MergeStrategy::{Overwrite, KeepExisting, Error, AppendArrays}` 与可插拔
  `MergePolicy` trait/闭包；对象递归合并（保留左侧成员顺序、追加新成员），数组除
  `AppendArrays` 外整体替换；每次冲突记录 `Conflict { pointer, left, right, left_tag,
  right_tag }` 双方来源；多输入按顺序两两合并，冲突按事件记录。
- `diff` 为确定性语义 diff：对象按原始键字节排序且成员顺序无关，数组按下标；
  `DiffEntry { kind: Added|Removed|Changed, pointer, old, new }`；数组移除按降序
  生成，保证顺序应用 patch 下标有效。`Diff::to_bytes` 输出 `fh_data.diff.v2\0`（0.4.3 起升级版本前缀以区别旧 canonical 载荷）
  前缀的确定性字节串。
- `PatchOp::{Add, Remove, Replace}` 均携带期望旧值校验；`Patch::apply/validate`
  在 `Value` 树上验证并重建 owned `Doc`；非法指针/缺失键/重复键/越界/类型不符/
  旧值不匹配均返回 `Err`，失败不修改输入文档。对象键顺序保持既有成员，新增键按
  diff 顺序追加；语义相等性由 `Doc` 顺序无关比较判定。

### 2.5 规范化内容哈希与流式摘要（DATA-R05）

- 规范定义与测试向量见 `docs/CANONICAL.md`：版本前缀
  `fh_data.canonical.v1\0`、类型 tag、`u32` 长度前缀、对象键按原始字节排序、
  `Dec` NaN/±0 规范化、Text/Bin 域分离。
- 提供 `CanonicalSink` 外部 hasher/writer 扩展点、`write_canonical_node` /
  `write_canonical` / `canonical_bytes`、`StableHasher`/`Sha256`/`stable_hash`。
- 流式摘要不构造整份输出缓冲；根数组/标量路径零分配；对象仅对成员排序使用
  O(m) 临时工作区。FhBin 主编码不变。

### 2.6 轻量 Schema / 批量校验（DATA-R06，可选 feature）

- 新增可选 feature `schema`（无第三方依赖）；feature 关闭时 `src/schema.rs` 不编译、
  公共类型不导出、零代码/零依赖增量。
- `Schema { kind: SchemaKind, default }` 描述符支持 Any/Null/Bool/Int/Dec/Text/Bin
  类型、范围、文本/字节长度、枚举、数组元素与长度、对象属性/必填/额外属性、默认值。
- `Schema::validate` / `validate_schema` 单次遍历收集全部错误，输出借用文档键的
  `Diagnostic`（路径、错误码、期望/实际类型、带 `SourceMap` 的字节与行列位置）；
  默认值通过 `Schema::apply_defaults` 递归补齐缺失对象属性。
- `JsonSchemaMapping` 扩展点/`Schema::to_json_schema` 输出基础 JSON Schema 文本；
  合法 UTF-8 文本/键按普通 JSON 转义；`Value::Bytes`、非法 UTF-8 `TextBytes`、非有限
  `Dec` 使用带 `$fh_data` 类型标记的对象表示，非 UTF-8 属性键通过 `x-fh-data-raw-*`
  扩展或 `try_to_json_schema` 显式 `InvalidUtf8` 处理；FH 领域语义仍留在 `fh_spec`。

### 2.7 格式解析与 serde 解耦（DATA-R07）

- Feature 调整为：

  | Feature | 依赖 | 说明 |
  |---|---|---|
  | `default = ["formats"]` | 聚合 | 默认包含 JSON/TOML/MessagePack，不再隐含 `serde` |
  | `json` | 无 | 自有严格 JSON 解析/写出 |
  | `toml` | `toml_edit`（`default-features=false, features=["parse","unbounded"]`） | 自有确定性写出；解析器直接读 `ImDocument` 保留源 span，不再依赖 `toml`/`serde` |
  | `msgpack` | 无 | 自有严格 MessagePack 解析/写出 |
  | `formats` | `json` + `toml` + `msgpack` | 聚合 |
  | `serde` | `serde` | 仅显式启用时提供 `Serialize`/`Deserialize` |
  | `schema` | 无 | 轻量校验原语 |

- 依赖闭包（`cargo tree --no-default-features --features formats`，含根与重复
  proc-macro 行）由 0.3.0 的 38 行减少到 20 行；`formats` 不再引入 `serde`、
  `serde_json`、`rmp-serde`、`toml`。`--no-default-features` 仍只含
  `tracing`/`getrandom` 必需基线闭包；`--no-default-features --features schema`
  与核心闭包一致。
- 兼容性：格式 API 签名与行为保持；显式依赖 `serde` 的用户需启用 `features=["serde"]`。
  该调整属于 0.x 次版本行为变更，记录于 CHANGELOG/ADR 与 fh_docs 依赖基线。

### 2.8 大文档流式访问与内存核算（DATA-R08）

- `DocCursor`（固定 129 层帧栈 + `PathStack`，按扁平子树长度 O(1) 前进）发出
  `Enter`/`Leave` 事件；`DocVisitor`/`walk_doc`/`walk_view` 支持 `Continue`/
  `SkipChildren`/`Stop`；全程零堆分配、零拷贝。
- `DocMemory` 与 `Doc::memory_usage`/`logical_size`/`DocView` 对应方法提供节点存储、
  键表、主缓冲、aux、文本/字节负载、逻辑大小与总使用字节；`DocMemory::to_decode_limits`
  与 `DecodeLimits::from_memory_usage` 映射为解码资源限制。大文档 100k 节点遍历
  与内存核算零分配。

### 2.9 API 稳定化与发布（DATA-R09）

- 版本 0.4.0（次版本，0.x 语义）；`api/fh_data.api` 快照同步更新；`0.3.0` 既有
  公共项保持，新增项均为追加；新增 `docs/CANONICAL.md`、`docs/REFACTOR_REPORT.md`、
  本 ADR 与示例/COOKBOOK 场景；CHANGELOG 记录 Added/Changed/Performance。
- FH 侧集成（DATA-R10）因当前工作区无 `fh_spec`/`fh_dev`/`fh_review`/`fh_fault`
  目标仓库而阻塞，已在 `docs/REFACTOR_REPORT.md` 与整改状态表中记录阻塞证据与
  可复用验证入口。

## 3. 后果

- 正面：诊断/合并/diff/摘要/校验原语可被上层复用且不绑定 FH 语义；格式 feature
  裁剪清晰，不再被迫引入 serde；大文档遍历与哈希无额外整份分配；二进制/核心
  路径与 FhBin v2 字节格式不变。
- 成本/风险：`SourceMap` 仅在显式 `*_with_source` 时分配并增加解析开销（基准见
  `docs/REFACTOR_REPORT.md`）；`schema` 为可选能力，FH 领域约束仍由上层实现；
  `TraceContext` 跨仓库采用需 `fh_rpc` RPC-R02 合入；0.4.0 起依赖格式默认不再
  传递启用 `serde`，既有下游需按需显式启用。
