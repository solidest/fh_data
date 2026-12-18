# 错误码表

`fh_data::Error` 为 `Copy`、无堆分配的轻量结构：`ErrorCode` + 可选源位置 `pos: u32` + 可选辅助字段 `aux: u32`。`ErrorCode` 标记 `#[non_exhaustive]`，允许未来追加；`Display` 时才格式化为可读文本。`Error::simple()` 不带位置，`Error::new(code, pos)` 记录字节偏移/节点下标/字段位置；具体语义以下表说明。

## FhBin 解码与校验

| `ErrorCode` | 含义 | 常见触发 |
|---|---|---|
| `InvalidHeader` | FhBin v2 头部字段非法或自相矛盾 | magic 非 `FHB2`、flags 未知位、`dict/extra` 标志置位但长度字段为 0、头部与区段长度和超过 `u32::MAX` |
| `UnsupportedVersion` | 不支持的格式版本 | 头部 `version != 2`（含已移除的 version 1） |
| `Truncated` | 输入在读取长度/负载前结束 | FhBin 输入不足 10 字节头部、头部声明总长度大于输入、节点/字符串/键/字典条目长度超过剩余输入；MessagePack 读取 tag、长度、整数/浮点负载、str/bin 字节或带长度容器成员时到达输入末尾 |
| `UnexpectedEof` | 期望节点或定长负载时到达流末尾 | FhBin 节点流为空或读完标记后缺少节点、`Dec` 负载不足 8 字节；MessagePack 规范截断路径可按该码报告 |
| `InvalidTag` | 节点流中出现未知/保留 tag | tag 落在保留区 `0xE9..=0xFF`；`as_str()` 读取非 `Text` 也使用此码 |
| `InvalidVarint` | varint 非最短形式或溢出 | 续位编码多字节冗余、超过 10 字节、第 10 字节不是 `0x01` |
| `LengthOverflow` | 长度超过 `u32` / 4 GiB 文档范围 | 构造/编辑导致节点、键、字节缓冲或承载长度超限；非最短长度检查通过但总长溢出 |
| `LimitExceeded` | 超过实现上限或调用方资源限制 | 头部/节点表计数超出 `u32` 限制；字典条目数或节点规模上限；`decode_with_limits` 与格式 `from_*_with_limits` 的节点/键/逻辑分配字节预算超限 |
| `DepthLimit` | 嵌套深度超过 128 | 解码/构造/编辑/`Value` 转换时容器嵌套大于 128 层；JSON / TOML / MessagePack 解析超过深度上限（TOML 的根表计为第 1 层，表头/点号键/内联表/数组均计入） |
| `DuplicateKey` | 同一对象内成员键重复 | FhBin 解码/严格校验/`to_mut()`/serde 反序列化发现重复键；`DocMut` 构造值对象含重复键；JSON 对象重复键（含转义后等价键）、TOML 重复键/重复表、MessagePack 重复 map 键（str/bin 键按原始字节比较） |
| `InvalidStructure` | 结构不自洽或非规范 tag | 段长度/尾随数据不一致、非规范长 tag（`0x03` 编码 fixint 值、长 Text/Bin len≤15、长容器 count≤15）、容器 child_count/subtree_size 不匹配、单根约束违反、键/字节偏移越界、对象成员缺少键、`validate` 发现内部不变量破坏 |
| `InvalidUtf8` | 需要合法 UTF-8 的文本/键非法 | `as_str()`、`to_mut()`、严格校验、编码未验证 `Text`、serde 序列化含非法 UTF-8；JSON 输入非 UTF-8 / JSON 输出 Text 或对象键非法；TOML 输出 Text 或对象键非法；MessagePack str 值/str map 键非法或输出 Text 非法；原始字节仍可通过 `as_str_raw_bytes()`/`as_bytes()` 访问 |

## 数值解析与格式化

| `ErrorCode` | 含义 | 常见触发 |
|---|---|---|
| `ParseIntOverflow` | 整数文本超出 `i64` 范围 | `parse_i64` 溢出（含超长数字串） |
| `InvalidNumber` | 数值文本语法非法或产生非有限值 | `parse_i64`/`parse_f64` 输入非法字符或空串；`format_i64` 输入非法 |
| `NumberOutOfRange` | 浮点数解析下溢/超范围 | `parse_f64` 得到无穷或非零数下溢为 0（如 `1e999`、`1e-400`） |

## 访问与编辑

| `ErrorCode` | 含义 | 常见触发 |
|---|---|---|
| `InvalidPath` | 点/方括号路径或 RFC 6901 指针语法非法 | 空路径片段、未闭合 `[`、错误转义等 |
| `NotFound` | 节点/对象/路径目标不存在 | 编辑目标节点 id 越界、路径中间段不存在 |
| `KeyNotFound` | 对象成员键不存在 | `remove_key`/`take_key` 删除不存在的键 |
| `IndexOutOfBounds` | 数组下标越界或节点下标越界 | `insert_at`/`remove`/`take` 下标越界、`encode_node_fhbin` 根 id 越界 |
| `TypeMismatch` | 操作要求的容器类型不符 | 对非对象执行 `insert`/`key`，对非数组执行 `push`/`insert_at` |
| `KeyExists` | 插入已存在的键 | `insert_new` 遇到已存在键（容器保持不变） |
| `InvalidOperation` | 当前状态不允许该操作 | `DocBuilder` 未开始容器/对象缺少 `key`/未结束容器即 `finish`；不匹配的 `end_array`/`end_object`；`write_json`/`write_msgpack` 底层 `io::Write` 写入失败（无独立 I/O 错误码，映射为该码） |

## 外部格式适配（JSON / TOML / MessagePack）

| `ErrorCode` | 含义 | 常见触发 |
|---|---|---|
| `UnsupportedType` | 格式不支持该根类型或值类型 | TOML 写出时根不是 `Object`；MessagePack 解码 `ext` 扩展类型（`0xc7`–`0xc9`、`0xd4`–`0xd8`） |
| `UnsupportedValue` | 值在当前格式中无表示 | JSON 写出 `Bin` 或非有限 `Dec`；TOML 写出 `Null`/`Bin`、混合数组含 `Object`、数组元素/嵌套数组中出现 `Object` 但非表数组形态 |
| `InvalidKeyType` | 键类型不满足格式要求 | MessagePack `map` 的键不是 `str` 或 `bin`（整数、浮点、布尔、nil、数组、map、ext 等） |
| `ValueOutOfRange` | 值超出 `fh_data` 值模型范围 | MessagePack 无符号整数（`uint64`）大于 `i64::MAX` |
| `InvalidSyntax` | 外部格式语法错误 | JSON 严格 RFC 8259 语法错误（注释、尾逗号、单引号、非有限字面量、前导零、非法转义、未转义控制字符、尾随数据、BOM 等）；TOML 语法错误（含 `span` 起始位置）与 TOML 整数/浮点字面量越界 |

格式相关语义补充：

- JSON 整数超 `i64` 返回 `ParseIntOverflow`；浮点溢出/下溢丢精度返回 `NumberOutOfRange`；`from_json_slice` 非法 UTF-8 返回 `InvalidUtf8`（位置为 `valid_up_to`）。
- TOML 重复键/重复表返回 `DuplicateKey`；语法错误 `pos` 取自解析器错误 `span` 起点。
- MessagePack 截断统一返回 `Truncated`；尾随多余字节返回 `InvalidStructure`；保留 tag `0xc1` 返回 `InvalidTag`；`from_msgpack_owned` 不复制输入 `Vec`。
- 格式解析/生成失败不返回部分文档；`to_json_vec`/`write_json`/`to_msgpack_vec`/`write_msgpack` 在写出前先完成对象键唯一性与不可表示值校验（`write_*` 校验失败时不写入任何字节）；输出大小超过 4 GiB 返回 `LengthOverflow`。
- JSON/TOML 对象键与文本值必须为合法 UTF-8；MessagePack 输出对象键时，合法 UTF-8 键编码为 `str`，非法 UTF-8 键编码为 `bin`（解码保持字节精确往返）。

## tracing 错误事件约定（0.3.0）

`fh_data` 0.3.0 起在解码、编码、格式解析/序列化与资源限制错误返回前，于当前 `tracing` Span 内输出错误/告警事件（不改变本表错误码、位置与 `Result<_, Error>` 语义）：

- `target = "fh_data"`，事件消息 `"fh_data.error"`；字段 `code`（本表 `ErrorCode::name()` 静态字符串）、`pos`（可选，`Error::position()`）、`operation`（`decode`/`encode`/`from_json`/`to_json`/`from_toml`/`to_toml`/`from_msgpack`/`to_msgpack`）、`format`（`fhbin`/`json`/`toml`/`msgpack`）、`bytes`（可选输入/输出字节数）。
- 级别：`InvalidStructure`、`LengthOverflow`、`InvalidOperation` 为 `error`；其余（`InvalidHeader`/`UnsupportedVersion`/`Truncated`/`UnexpectedEof`/`InvalidTag`/`InvalidVarint`/`LimitExceeded`/`DepthLimit`/`DuplicateKey`/`InvalidUtf8`/`ParseIntOverflow`/`InvalidNumber`/`NumberOutOfRange`/`UnsupportedType`/`UnsupportedValue`/`InvalidKeyType`/`ValueOutOfRange`/`InvalidSyntax` 等）为 `warn`。
- 字段为静态/借用值，不构造格式化字符串；无 subscriber 时事件不产生输出且热路径不分配。
- 对应 Span 字段与命名见 [docs/adr/0003-tracing-baseline.md](adr/0003-tracing-baseline.md) 与 README「故障追溯与 tracing 基线」。

## 结构化诊断与 0.4.0 新能力错误映射

0.4.0 不改变 `Error` 的 `Copy`/无堆分配形态与既有错误码；新增 API 复用并明确以下错误码：

| 新能力 | 涉及错误码 | 说明 |
|---|---|---|
| `SourceMap` / `*_with_source` | `InvalidSyntax`、`DuplicateKey`、`InvalidUtf8`、`DepthLimit`、`LimitExceeded` 等 | 与对应 `from_*` 解析错误完全一致（仅额外返回 `SourceMap`）；源位置查询越界/不存在返回 `None` |
| `Diagnostic` / `Doc::diagnose_error` | 原 `ErrorCode` 不变 | 诊断携带路径、期望/实际 `ValueTag`、字节区间与可选 `LineCol`；`Error::position()` 被解释为节点 id 以查询路径/位置；`Display` 不分配堆内存 |
| `TraceContext::decode` | `Truncated` | 输入长度不是恰好 25 字节 |
| `merge` / `merge_with_strategy(Error)` | `KeyExists` | 出现冲突且策略为 `Error`；空输入返回 `InvalidOperation`；输入文档读取非法文本/结构返回 `InvalidStructure` |
| `diff` / `Patch` / `apply_patch` | `InvalidPath`、`KeyNotFound`、`KeyExists`、`IndexOutOfBounds`、`TypeMismatch`、`InvalidOperation` | 非法 JSON Pointer、缺失键、Add 已存在键、数组下标越界、父容器类型不符、空指针 Add/Remove 或旧值不匹配；失败不修改输入 |
| `canonical_bytes` / `stable_hash` / `write_canonical` | `InvalidUtf8`、`DuplicateKey`、`LengthOverflow`、`InvalidStructure` | 非法 UTF-8 `Text`/对象键、重复对象键、长度超 `u32`；流式摘要与一次性相同 |
| `Schema::validate` / `validate_schema` | `TypeMismatch`、`ValueOutOfRange`、`UnsupportedValue`、`UnsupportedType`、`KeyNotFound`、`InvalidUtf8` | 期望/实际 `ValueTag` 与路径填入 `Diagnostic`；缺失必填键 `KeyNotFound`、枚举不匹配 `UnsupportedValue`、额外属性 `UnsupportedType`、范围/数组长度 `ValueOutOfRange`、NaN 范围 `ValueOutOfRange` |
| 流式访问 / 内存核算 | 无 | `DocCursor`/`walk_doc`/`memory_usage`/`to_decode_limits` 返回 `Option`/值，不 panic、零分配 |

二进制格式（FhBin / MessagePack）没有文本行列信息；其 `Error::position()` 保持字节偏移语义，可配合 `Doc::path_of`/`Doc::diagnose_error` 得到节点路径与值类型，但不产生 `SourceMap` 行列。

### JSON Pointer 键编码（0.4.1）

`PathStack`、`Diagnostic`、`Diff`、`Conflict` 与 `patch` 生成/解析的 RFC 6901 风格 pointer 对任意原始键字节无损编码：

- 合法 UTF-8 键保持标准 `~0`（`~`）/`~1`（`/`）转义与原始 Unicode 字节；
- 非 UTF-8 键的每个非法字节（均 ≥ 0x80）编码为 `~xx`（小写两位十六进制），例如键 `[0xff, b'/', b'~', 0x80]` → `/~ff~1~0~80`；
- 因为标准转义下字面 `~` 始终写成 `~0`，`~8x`..`~fx` 不会与合法 UTF-8 键冲突；解析器对 `~0`/`~1`/`~xx` 之外或非法十六进制转义返回 `InvalidPath`（`Doc::pointer` 返回 `None`）。
- `SourceMap::line_col` 对超出 `source_len()` 的偏移或落在多字节 UTF-8 续字节上的偏移返回 `None`（列按 Unicode 标量计数，仅接受字符边界；`source_len()` 自身可作为 EOF 边界查询）。
- `Schema::to_json_schema` 输出始终是合法 JSON（0.4.4）：合法 UTF-8 `Value::Text`/`TextBytes` 与属性/required 键使用普通 JSON 转义（`~` 不变）；`Value::Bytes`、非法 UTF-8 `TextBytes`、非有限 `Dec` 分别输出带 `$fh_data` 类型标记的对象（`bytes`/`text_bytes`/`dec`）以与 JSON 字符串/数值区分并与 `value_eq` 一致；非 UTF-8 属性/required 键进入 `x-fh-data-raw-*` 扩展字段，`Schema::try_to_json_schema` 返回 `InvalidUtf8`。
- `DocMemory::to_decode_limits` 在 `key_count > 32` 时将宽对象校验 scratch 最坏预算 `(key_count + key_count/2) × 8` 字节、字典去重 scratch 预算 `key_count × size_of::<(u64, &[u8])>()` 字节与外部格式 `validate_unique` KeySet 预算 `(key_count*3/2).next_power_of_two() × 8` 字节计入 `max_alloc_bytes`；解码器与 JSON/TOML/MessagePack 解析器在分配相应 scratch 前执行预算检查（超限 `LimitExceeded`）。
- JSON 转义解析在每次追加前检查完整峰值预算（保留 scratch 容量 + 待复制 aux 字节 + 待追加 Node/KeyRef），且新 capacity 限制在剩余预算一半内，超限立即 `LimitExceeded`；TOML `from_*_with_limits` 在有限 `max_alloc_bytes` 下先执行源码总长度硬上限 `max_alloc_bytes * 8 + 262_144` 与有效内容启发式上限 `max_alloc_bytes + 4096`（跳过字符串外空白/注释，字符串按估算解码字节长度计数，避免 `\uXXXX` 密集/注释填充绕过或误拒）的预检查（不是解析器内存硬上限，`toml_edit` 非增量；需要严格解析器内存上限时须额外实施外部输入长度上限），转换期仍执行节点/键/aux 精确限制。
- `Patch::apply`/`validate` 与 `Schema::apply_defaults` 共用 `value_to_doc`，会递归校验 `Value::Object` 键唯一性，重复键返回 `DuplicateKey`（不会生成非法文档）。
- `Diff::to_bytes` 使用 `fh_data.diff.v2\0` 前缀（0.4.3 起）与无损条目值编码（任意原始 Text/Bin 字节与重复对象键均可区分），不返回错误或写入哨兵字节；输出确定性。旧 `v1` 载荷（canonical 前缀）与 v2 不兼容，由前缀区分。

## 位置与辅助字段约定

- `pos` 对解码错误通常为输入字节偏移；对编辑/访问错误多为节点下标或容器下标；`Error::simple` 使用 `u32::MAX` 哨兵，`Error::position()` 返回 `None`。
- `aux` 预留给需要附带偏移/长度或次级信息的内部/未来错误；未使用时为 0。
- 错误构造与传播不分配内存、不 panic；调用方可用 `code()`/`position()`/`aux()` 做程序化判断，或用 `to_string()` 生成描述。
