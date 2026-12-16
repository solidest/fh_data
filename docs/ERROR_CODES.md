# 错误码表

`fh_data::Error` 为 `Copy`、无堆分配的轻量结构：`ErrorCode` + 可选源位置 `pos: u32` + 可选辅助字段 `aux: u32`。`ErrorCode` 标记 `#[non_exhaustive]`，允许未来追加；`Display` 时才格式化为可读文本。`Error::simple()` 不带位置，`Error::new(code, pos)` 记录字节偏移/节点下标/字段位置；具体语义以下表说明。

## FhBin 解码与校验

| `ErrorCode` | 含义 | 常见触发 |
|---|---|---|
| `InvalidHeader` | FhBin v2 头部字段非法或自相矛盾 | magic 非 `FHB2`、flags 未知位、`dict/extra` 标志置位但长度字段为 0、头部与区段长度和超过 `u32::MAX` |
| `UnsupportedVersion` | 不支持的格式版本 | 头部 `version != 2`（含已移除的 version 1） |
| `Truncated` | 输入在读取长度/负载前结束 | 输入不足 10 字节头部、头部声明总长度大于输入、节点/字符串/键/字典条目长度超过剩余输入 |
| `UnexpectedEof` | 期望节点或定长负载时到达流末尾 | 节点流为空或读完标记后缺少节点、`Dec` 负载不足 8 字节 |
| `InvalidTag` | 节点流中出现未知/保留 tag | tag 落在保留区 `0xE9..=0xFF`；`as_str()` 读取非 `Text` 也使用此码 |
| `InvalidVarint` | varint 非最短形式或溢出 | 续位编码多字节冗余、超过 10 字节、第 10 字节不是 `0x01` |
| `LengthOverflow` | 长度超过 `u32` / 4 GiB 文档范围 | 构造/编辑导致节点、键、字节缓冲或承载长度超限；非最短长度检查通过但总长溢出 |
| `LimitExceeded` | 超过实现上限或调用方资源限制 | 头部/节点表计数超出 `u32` 限制；字典条目数或节点规模上限；`decode_with_limits` 的节点/键/分配字节预算超限 |
| `DepthLimit` | 嵌套深度超过 128 | 解码/构造/编辑/`Value` 转换时容器嵌套大于 128 层 |
| `DuplicateKey` | 同一对象内成员键重复 | 解码/严格校验/`to_mut()`/serde 反序列化发现重复键；`DocMut` 构造值对象含重复键 |
| `InvalidStructure` | 结构不自洽或非规范 tag | 段长度/尾随数据不一致、非规范长 tag（`0x03` 编码 fixint 值、长 Text/Bin len≤15、长容器 count≤15）、容器 child_count/subtree_size 不匹配、单根约束违反、键/字节偏移越界、对象成员缺少键、`validate` 发现内部不变量破坏 |
| `InvalidUtf8` | 需要合法 UTF-8 的文本/键非法 | `as_str()`、`to_mut()`、严格校验、编码未验证 `Text`、serde 序列化含非法 UTF-8；原始字节仍可通过 `as_str_raw_bytes()`/`as_bytes()` 访问 |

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
| `InvalidOperation` | 当前状态不允许该操作 | `DocBuilder` 未开始容器/对象缺少 `key`/未结束容器即 `finish`；不匹配的 `end_array`/`end_object` |

## 位置与辅助字段约定

- `pos` 对解码错误通常为输入字节偏移；对编辑/访问错误多为节点下标或容器下标；`Error::simple` 使用 `u32::MAX` 哨兵，`Error::position()` 返回 `None`。
- `aux` 预留给需要附带偏移/长度或次级信息的内部/未来错误；未使用时为 0。
- 错误构造与传播不分配内存、不 panic；调用方可用 `code()`/`position()`/`aux()` 做程序化判断，或用 `to_string()` 生成描述。
