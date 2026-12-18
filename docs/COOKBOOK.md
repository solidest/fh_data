# fh_data 使用指南（Cookbook）

按场景组织的短示例。完整 API 见 [README.md](../README.md)、[docs/DESIGN.md](DESIGN.md) 与 `cargo doc --open`。

## 1. 零拷贝解码与生命周期

`decode(&bytes)` 返回借用输入缓冲的 `Doc<'_>`；`Text`/`Bin`/键字节直接指向 `bytes`，只要文档存活就不能修改输入：

```rust
use fh_data::decode;

let bytes = doc.encode_fhbin()?;
let decoded = decode(&bytes)?;          // 零拷贝借用 bytes
let name = decoded.get_path("user.name").unwrap().as_str()?; // &str 生命周期绑定 bytes
assert!(decoded.validate()?);
# Ok::<(), fh_data::Error>(())
```

需要独立所有权或跨线程共享时：

- `decode_owned(bytes)`：把输入 `Vec<u8>` 直接移入文档（不复制字节）。
- `doc.to_owned()`：深拷贝为 `Doc<'static>`。
- `Arc<Doc>`：`Doc` 是 `Send + Sync`，可通过 `Arc` 跨线程共享。

## 2. 构造、冻结与缓冲复用

```rust
use fh_data::{DocBuilder, DocMut, Value};

// 追追加构造
let mut b = DocBuilder::new();
b.begin_object()?;
b.key(b"id")?;
b.int(42)?;
b.key(b"tags")?;
b.begin_array()?;
b.str("a")?;
b.end_array()?;
b.end_object()?;
let doc = b.finish()?;

// 可写文档 + 借用标量写入（不构造临时 String/Value）
let mut m = DocMut::empty_object();
m.insert_int(0, b"id", 42)?;
m.insert_text(0, b"name", "device-000001")?;
m.insert_bool(0, b"on", true)?;
m.set_path_int("level", 2)?;
m.set_path_text("nested.note", "ok")?; // 中间对象需已存在
let frozen = m.freeze(); // 移动 Store，无复制无重排

// 归还缓冲给 builder，循环复用零新分配
let mut b = frozen.into_builder();
b.reset();
b.begin_object()?;
b.key(b"k")?;
b.int(1)?;
b.end_object()?;
# Ok::<(), fh_data::Error>(())
```

`DocBuilder::with_source(&src)` + `str_borrowed`/`bytes_borrowed` 可把外部源缓冲中的切片零拷贝写入文档（切片必须完全落在 `src` 内）；混合写入的复制字节进入 `aux` 缓冲。

## 3. 对象编辑与原子性

- `insert` 是 upsert（键存在保持原位置更新；不存在追加到末尾）；`insert_new` 在键已存在时返回 `KeyExists` 且不修改容器。
- `insert_text` / `insert_bytes` / `insert_int` / `insert_dec` / `insert_bool` 与 `set_*` / `set_path_*` 为借用写入便捷接口，语义分别与 `insert` / `set` / `set_path` 一致，避免临时 `Value`/`String`。
- 所有可失败的检查（类型、下标、路径、键存在性、长度/深度）在修改前完成；出错时原文档不变。
- 宽对象（>32 成员）自动维护惰性哈希索引，重复 `get_key`/`insert`/`remove` 保持均摊 O(1)。
- 删除/替换后的死字节可用 `compact()` / `shrink_to_fit()` 清理并回收容量。

```rust
use fh_data::{DocMut, Value};
let mut m = DocMut::empty_object();
m.insert(0, b"items", Value::Array(Vec::new()))?;
m.insert_new(0, b"id", 1)?;
assert!(m.insert_new(0, b"id", 2).is_err()); // 原状态不变
m.set_path_int("items[0]", 7)?;               // 数组末尾追加
m.insert_text(0, b"label", "demo")?;
m.as_doc().validate()?;
# Ok::<(), fh_data::Error>(())
```

## 4. 宽对象查找与索引

```rust
use fh_data::{DocBuilder, decode};

let mut b = DocBuilder::new();
b.begin_object()?;
for i in 0..1024 {
    b.key(format!("key_{i:04}").as_bytes())?;
    b.int(i)?;
}
b.end_object()?;
let doc = b.finish()?;
let bytes = doc.encode_fhbin()?;
let decoded = decode(&bytes)?;
let idx = decoded.object_index(0).unwrap();
let node = decoded.node(idx.get(b"key_0512").unwrap());
assert_eq!(node.as_i64(), Some(512));
# Ok::<(), fh_data::Error>(())
```

`object_index(node)` 构建单个开放寻址对象索引；`build_indexes(min_members)` 批量构建。`get_key` 本身对 ≤8 成员线性查找、对宽对象保持正确且无 O(m²) 依赖。

## 5. 解码不受信任输入（资源限制）

```rust
use fh_data::{decode_with_limits, DecodeLimits};

let limits = DecodeLimits {
    max_nodes: 1_000_000,
    max_keys: 200_000,
    max_alloc_bytes: 32 << 20, // nodes + keys + 宽对象校验 scratch 逻辑容量
};
match decode_with_limits(untrusted_bytes, limits) {
    Ok(doc) => { doc.validate()?; /* 使用 */ }
    Err(e) => { /* LimitExceeded 或具体格式错误 */ }
}
# Ok::<(), fh_data::Error>(())
```

默认 `decode`/`decode_owned` 不限制且不增加热路径分支；`decode_owned_with_limits` 对应自有输入。详见 [ADR 0002](adr/0002-decode-limits.md)。

## 6. 校验与比较/哈希

- `validate()`：结构不变量、偏移/范围、flags、深度、键索引；不校验 UTF-8。
- `validate_strict()`：额外校验所有 Text 与键的 UTF-8。
- `Doc`/`NodeView` 相等比较：`Dec` 精确比较（`-0.0 == +0.0`、`NaN == NaN`，无容差）；`Object` 默认顺序无关，`eq_ordered()` 要求顺序一致；`Hash` 与相等语义一致。
- `as_str()` 只在合法 UTF-8 时返回 `&str`；非法 UTF-8 文本/键可通过 `as_str_raw_bytes()` / `key_bytes()` 以原始字节访问。

## 7. FhBin v2 与旧版本

当前仅支持 FhBin version 2（紧凑头部 10/14/18 字节、FixInt/短容器/短文本短字节 tag）。旧 v1 文档会返回 `UnsupportedVersion`；如需迁移，可用 `fh_data 0.1.0` 解码旧文档后以新版重新编码。完整字节布局见 [docs/FHBIN_SPEC.md](FHBIN_SPEC.md)。

## 8. serde 互操作（可选 feature）

启用 `features = ["serde"]` 后，`Doc`/`DocView`/`NodeView` 实现 `Serialize`，`Doc<'a>` 实现 `Deserialize`（经 `DocBuilder` 构造 owned 文档）。注意：

- 文本格式（如 JSON）可能将 `Bin` 表示为数字数组或拒绝非 UTF-8 键/文本；非法 UTF-8 `Text` 序列化返回错误。
- 非有限浮点在 JSON 中可能输出 `null` 等格式特定表示。
- 反序列化对象重复键会被拒绝（`DuplicateKey`）。


## 9. 外部格式互操作（JSON / TOML / MessagePack，默认启用）

0.2.0 起默认构建启用 `formats`（包含 `json`、`toml`、`msgpack`；0.4.0 起与 `serde` 解耦，不再传递启用 `serde`）；使用 `default-features = false` 可裁剪为仅保留 `tracing`/`getrandom` 必需基线依赖。完整映射与限制见 [README.md](../README.md) 与 [docs/UPGRADE.md](UPGRADE.md)。

```rust
use fh_data::Doc;

// JSON：借用解析零拷贝；转义内容写入内部 aux；owned 形式直接移动 String
let src = r#"{"name":"sensor-7","readings":[1,2.5,true,null]}"#;
let json_doc = Doc::from_json(src)?;
assert!(json_doc.get_path("readings[1]").unwrap().is_dec());
let compact = json_doc.to_json_string()?;       // 紧凑、确定性
let owned = Doc::from_json_owned(compact)?;     // 不复制输入缓冲
let mut out = Vec::new();
json_doc.write_json(&mut out)?;                 // 流式写入

// TOML：根必须为表；日期时间解析为规范化 RFC 3339 Text，反向按字符串写出
let toml_doc = Doc::from_toml("title = \"demo\"\n[db]\nport = 5432\n")?;
let toml_text = toml_doc.to_toml_string()?;

// MessagePack：str/bin 严格区分；map 键仅 str/bin；from_msgpack 零拷贝
let bytes = toml_doc.to_msgpack_vec()?;
let mp = Doc::from_msgpack(&bytes)?;            // 借用 bytes
let mp_owned = Doc::from_msgpack_owned(bytes)?; // 移动 Vec<u8>，不复制
let mut sink = Vec::new();
mp.write_msgpack(&mut sink)?;
# Ok::<(), fh_data::Error>(())
```

格式差异与报错要点：

| 值 / 场景 | JSON | TOML | MessagePack |
|---|---|---|---|
| `Null` | `null` | 写出 `UnsupportedValue` | `nil` |
| `Bin` | 写出 `UnsupportedValue` | 写出 `UnsupportedValue` | `bin`（与 `Text` 不互转） |
| 非有限 `Dec` | 写出 `UnsupportedValue` | `nan` / `inf` / `-inf` | `float64` 位型保留 |
| 对象键 | 必须 UTF-8（非法键写出 `InvalidUtf8`） | 必须 UTF-8（非法键写出 `InvalidUtf8`） | `str`/`bin`；解码仅接受这两类键（其他 `InvalidKeyType`），写出合法 UTF-8 键为 `str`、否则 `bin` |
| 数组内 `Object` | 普通数组 | 直接成员全为 `Object` 时输出 `[[表数组]]`；混合/嵌套不可表示返回 `UnsupportedValue` | `array` |
| 根类型 | 任意值 | 必须为表（空文档为空 `Object`；非对象写出 `UnsupportedType`） | 任意值 |
| 重复键 | `DuplicateKey` | `DuplicateKey` | `DuplicateKey`（按原始键字节） |
| 深度 / 长度 | ≤128 / ≤4 GiB | ≤128 容器（根表计 1）/ ≤4 GiB | ≤128 / ≤4 GiB |

补充事项：

- JSON 严格 RFC 8259：拒绝注释、尾逗号、单引号、非有限字面量、前导零、未转义控制字符与尾随数据；整数超出 `i64` 返回 `ParseIntOverflow`，浮点溢出/下溢丢精度返回 `NumberOutOfRange`。
- MessagePack 无符号整数 > `i64::MAX` 返回 `ValueOutOfRange`；`ext` 扩展类型返回 `UnsupportedType`；截断返回 `Truncated`，保留 tag `0xc1` 返回 `InvalidTag`。
- TOML 大写日期/空格分隔等会按 RFC 3339 规范化（如 `1979-05-27 07:32:00Z` → `1979-05-27T07:32:00Z`）；反向输出为普通字符串，映射不可逆。
- `write_json` / `write_msgpack` 先校验文档再写出（校验失败不会写入部分数据）；底层 `io::Write` 错误映射为 `InvalidOperation`。

## 10. 源位置定位与结构化诊断（0.4.0）

```rust
use fh_data::{Doc, Error, ErrorCode, LineCol};

let src = "{\n  \"server\": {\n    \"port\": \"oops\"\n  }\n}\n";
let (doc, map) = Doc::from_json_with_source(src)?;
let span = map.span_by_path(&doc, "server.port").unwrap();
assert_eq!(src[span.byte_range()], "\"oops\"");
assert_eq!(span.start(), LineCol { line: 3, column: 13 });

// Any node can be resolved back to its document path (borrowing keys, zero alloc).
let node = doc.get_path("server.port").unwrap();
let path = doc.path_of(node.id()).unwrap();
assert_eq!(path.to_pointer_string(), "/server/port");

// Build a structured diagnostic from an Error whose position is a node id.
let err = Error::new(ErrorCode::TypeMismatch, node.id());
let diag = doc.diagnose_error(err, Some(&map));
assert_eq!(diag.pointer(), "/server/port");
assert_eq!(diag.start, Some(LineCol { line: 3, column: 13 }));
// Binary formats have no line/column; only byte offsets/paths apply.
# Ok::<(), fh_data::Error>(())
```

同样提供 `from_json_slice_with_source`、`from_json_owned_with_source` 与
`from_toml_with_source` / `from_toml_slice_with_source` / `from_toml_owned_with_source`。
普通解析接口不收集 span、无额外分配。

## 11. 多文档合并、来源追踪与 diff/patch（0.4.0）

```rust
use fh_data::{merge_with_origin, merge_with_strategy, Diff, MergeInput, MergeStrategy, Patch};

let base = Doc::from_json(r#"{"a":1,"arr":[1,2]}"#)?;
let overlay = Doc::from_json(r#"{"a":2,"arr":[3],"new":true}"#)?;
let inputs = [
    MergeInput { id: "base.json", doc: &base, source_map: None },
    MergeInput { id: "overlay.json", doc: &overlay, source_map: None },
];
let res = merge_with_origin(&inputs)?;
assert_eq!(res.doc.get_path("a").unwrap().as_i64(), Some(2));
assert_eq!(res.origins.origin_by_path(&res.doc, "a").unwrap().doc_id, "overlay.json");
assert_eq!(res.conflicts[0].pointer, "/arr");

let appended = merge_with_strategy(&inputs, MergeStrategy::AppendArrays)?;
assert_eq!(appended.get_path("arr[2]").unwrap().as_i64(), Some(3));

let diff = base.diff(&overlay);
let patch: Patch = diff.to_patch();
patch.validate(&base)?;
let patched = patch.apply(&base)?;
assert!(diff(&patched, &overlay).is_empty());
# Ok::<(), fh_data::Error>(())
```

对象合并保留左侧成员顺序并追加右侧新成员；数组除 `AppendArrays` 外整体替换。
`Conflict` 同时给出 `left`/`right` 的 `Origin`（文档 id + `SourceSpan` 行列）与双方
`ValueTag`；自定义策略可实现 `MergePolicy` 或传入闭包。`Diff::to_bytes()` 输出确定性
字节串；patch 的 `Add/Remove/Replace` 会校验期望旧值，非法 patch 返回 `Err` 且不改输入。

## 12. 规范化摘要与流式 hashing（0.4.0）

```rust
use fh_data::{stable_hash, CanonicalSink, StableHasher};

let a = Doc::from_json(r#"{"b":1,"a":true}"#)?;
let b = Doc::from_json(r#"{"a":true,"b":1}"#)?;
assert_eq!(stable_hash(&a)?, stable_hash(&b)?);      // 键序无关
assert_eq!(a.canonical_bytes()?, b.canonical_bytes()?);

// Streaming digest without a full canonical buffer; equivalent to one-shot.
let mut h = StableHasher::new();
h.write_doc(&a)?;
assert_eq!(h.finalize(), a.stable_hash()?);

// Plug in a custom sink (e.g. external hasher or writer).
let mut out = Vec::new();
fh_data::write_canonical(&a, &mut out)?;
# Ok::<(), fh_data::Error>(())
```

规范固定前缀 `fh_data.canonical.v1\0`、类型 tag、`u32` 长度、对象键原始字节排序、
`Dec` NaN/±0 规范化、Text/Bin 域分离；完整规范与测试向量见
[docs/CANONICAL.md](CANONICAL.md)。`CanonicalSink` 可接入外部 hasher。

## 13. 轻量 Schema 批量校验（`feature = "schema"`，0.4.0）

```rust
#[cfg(feature = "schema")]
{
    use fh_data::{validate_schema, Schema};

    let schema = Schema::object(
        vec![
            (b"name".to_vec(), Schema::text(Some(1), Some(32))),
            (b"port".to_vec(), Schema::int(Some(1), Some(65535)).with_default(fh_data::Value::Int(8080))),
        ],
        vec![b"name".to_vec()],
        false,
    );
    let (doc, map) = Doc::from_json_with_source("{\"name\": \"ok\", \"port\": 99999}")?;
    let errors = validate_schema(&doc, &schema, Some(&map));
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].pointer(), "/port");
    let filled = schema.apply_defaults(&Doc::from_json("{\"name\": \"x\"}")?)?;
    assert_eq!(filled.get_path("port").unwrap().as_i64(), Some(8080));
}
# Ok::<(), fh_data::Error>(())
```

支持类型/范围/枚举/必填/默认值/数组长度/路径约束；`validate_schema` 单次收集全部
错误（`Diagnostic` 含路径、错误码、期望/实际类型与可选 SourceMap 行列）。
`JsonSchemaMapping`/`Schema::to_json_schema` 提供 JSON Schema 映射扩展点；关闭
`schema` feature 零代码/零依赖增量。FH 领域语义仍由 `fh_spec` 实现。

## 14. 大文档零分配流式遍历与内存核算（0.4.0）

```rust
use fh_data::{walk_doc, DecodeLimits, DocCursor, DocVisitor, NodeView, PathStack, VisitControl};

struct Count(usize);
impl<'d> DocVisitor<'d> for Count {
    fn enter(&mut self, _node: NodeView<'d>, _depth: usize, _path: &PathStack<'d>) -> VisitControl {
        self.0 += 1;
        VisitControl::Continue
    }
}
let mut c = Count(0);
walk_doc(&doc, &mut c);
assert_eq!(c.0, doc.node_count());

// Manual cursor: enter/leave events, path, skip children.
let mut cursor = DocCursor::new(&doc);
while let Some(item) = cursor.next() {
    let _ = (item.event, item.depth, item.node.tag());
    let _ptr = cursor.path().to_pointer_string(); // allocates only if you ask for a String
}

let mem = doc.memory_usage();
assert_eq!(mem.total_bytes, mem.node_storage_bytes + mem.key_table_bytes + mem.primary_bytes + mem.aux_bytes);
let limits: DecodeLimits = DecodeLimits::from_memory_usage(&mem);
# Ok::<(), fh_data::Error>(())
```

`walk_doc`/`DocCursor`/`memory_usage` 在 10 万节点文档上均零堆分配；`DocMemory`
给出逻辑大小、节点存储、键表、主缓冲、aux 与总使用字节；`to_decode_limits()`
映射节点/键表预算供 `decode_with_limits` 使用。游标的 `path()` 借用文档，不分配。

## 15. 共享 `TraceContext` 线格式 helper（0.4.0）

```rust
use fh_data::TraceContext;

let ctx = TraceContext::from_raw(0x0102030405060708090a0b0c0d0e0f10, 0x1112131415161718, 0x01);
let wire: [u8; 25] = ctx.encode();       // 16B trace_id LE + 8B span_id LE + 1B flags
assert_eq!(TraceContext::decode(&wire)?, ctx);
assert_eq!(&ctx.trace_id_hex(), b"0102030405060708090a0b0c0d0e0f10");
assert_eq!(&ctx.span_id_hex(), b"1112131415161718");
# Ok::<(), fh_data::Error>(())
```

与 `fh_rpc` PREAMBLE 的 25 字节 `trace_context` 布局一致；`with_trace_context`
保留既有注入语义。
