# Canonical Encoding and Stable Digest (`fh_data.canonical.v1`)

本文件是 `fh_data` 0.4.0 规范化内容形式与稳定摘要的唯一规范说明。规范化形式独立于
FhBin 线格式与对象键插入顺序，用于内容寻址、审核包/证据摘要与跨格式一致性比对。
实现位于 `src/canonical.rs`，公开 API：`CANONICAL_PREFIX`、`CanonicalSink`、
`write_canonical`、`write_canonical_node`、`canonical_bytes`、`stable_hash`、
`StableHasher`、`Sha256` 以及 `Doc::canonical_bytes` / `Doc::stable_hash`。

## 1. 版本前缀与域分隔

每个完整文档的规范化字节流以固定 21 字节 ASCII 前缀开头（含结尾 NUL）：

```text
66 68 5f 64 61 74 61 2e 63 61 6e 6f 6e 69 63 61 6c 2e 76 31 00
f  h  _  d  a  t  a  .  c  a  n  o  n  i  c  a  l  .  v  1  \0
```

即 `b"fh_data.canonical.v1\0"`。`write_canonical_node` 输出单个节点的编码（不含前缀），
供调用方自行组帧；`write_canonical`/`canonical_bytes`/`stable_hash` 总是包含前缀。
未来不兼容变更必须递增 `vN` 前缀。

## 2. 编码规则

所有多字节整数均为小端。长度字段统一为 `u32` 小端，超出 `u32` 范围返回
`LengthOverflow`。

| 值类型 | Tag (1B) | 负载 |
|---|---|---|
| `Null` | `0x00` | 无 |
| `Bool(false)` | `0x01` | 无 |
| `Bool(true)` | `0x02` | 无 |
| `Int(i64)` | `0x03` | 8B 小端二进制补码 `i64` |
| `Dec(f64)` | `0x04` | 8B 小端规范化位型（见下） |
| `Text` | `0x05` | `u32` 字节长度 + 合法 UTF-8 原始字节（不转义、不补长度前缀外信息） |
| `Bin` | `0x06` | `u32` 字节长度 + 任意原始字节 |
| `Array` | `0x07` | `u32` 元素数 + 依序各元素规范编码 |
| `Object` | `0x08` | `u32` 成员数 + 按原始键字节升序排列的 `(u32 键长 + 键字节 + 值规范编码)` |

规则补充：

- **对象键排序**：按原始键字节的无符号字节序升序（`sort_unstable_by(|a,b| a.key.cmp(b.key))`），
  与插入顺序/来源无关；同一对象中重复键（若绕过构造器不变量）返回 `DuplicateKey`。
  键按原始字节输出，不进行 JSON 转义。
- **`Dec` 规范化**：任意 NaN 位型规范为 `0x7ff8_0000_0000_0000`（quiet NaN）；
  `-0.0` 与 `+0.0` 统一为 `0x0000_0000_0000_0000`；其余有限值与 ±Inf 按
  `f64::to_bits()` 原样输出（保留 `-0.0` 以外的符号/精度差异）。
- **文本与字节域分离**：`Text`（tag `0x05`）与 `Bin`（tag `0x06`）永远不可互换；
  `Text` 必须为合法 UTF-8（否则返回 `InvalidUtf8`），`Bin` 不做 UTF-8 校验。
- **长度前缀**：所有变长数据（Text/Bin/Object 键）与容器计数均带 `u32` 长度前缀，
  使编码无歧义且可流式解码；容器元素/成员数量与文档节点计数一致。
- **确定性**：同一语义文档（对象键顺序、浮点 NaN/零位型可不同）得到相同规范化字节；
  FhBin、JSON、TOML、MessagePack 解析得到的等价文档产生相同 `stable_hash`。
- **流式**：`write_canonical`/`StableHasher::write_doc` 不构造整份规范化输出缓冲；
  根数组/标量文档遍历不产生堆分配（对象成员排序使用与成员数成比例的临时数组）。
  `StableHasher` 基于纯 Rust SHA-256（`Sha256`），可接收外部 `CanonicalSink`
  写入或直接 `update` 原始字节。
- **与 FhBin 的关系**：规范化形式不改变 FhBin v2 字节格式；FhBin 编解码仍使用
  `docs/FHBIN_SPEC.md` 定义。FhBin 保留原始 `Dec` 位型；规范化仅计算摘要时归一化。

## 3. 测试向量

以下向量的十六进制字符串均已由 `tests/refactor_canonical.rs` 与 Python
`hashlib.sha256` 独立核对。

### 3.1 `{"b": 1, "a": true}`（或 `{"a": true, "b": 1}`）

规范化字节（`CANONICAL_PREFIX` + 对象）：

```text
66685f646174612e63616e6f6e6963616c2e76310008020000000100000061020100000062030100000000000000
```

分字段：

```text
prefix  : 66685f646174612e63616e6f6e6963616c2e76315c30
tag     : 08 (Object)
count   : 02000000 (2)
key "a" : 01000000 61, value true: 02
key "b" : 01000000 62, value int 1: 03 0100000000000000
```

SHA-256 摘要：

```text
0548431c310afbdc2330c0e9f3c6e55cfee4154eba8c33e6e06abf27b762d98e
```

根数组 `[1, 2]` 规范字节：

```text
66685f646174612e63616e6f6e6963616c2e7631000702000000030100000000000000030200000000000000
```

SHA-256 摘要：

```text
45a431f69028a42d53df3da495ec66972300598ae9a400e7c161c4eee82ea06b
```

### 3.2 数值规范化

- `[-0.0, 0.0, NaN, inf, -inf]` 中前三个分别规范化为
  `0000000000000000`、`0000000000000000`、`000000000000f87f`（小端 `0x7ff8000000000000`），
  `+inf = 000000000000f07f`，`-inf = 000000000000f0ff`。
- 根数组 `[1, 2]` 规范编码：`CANONICAL_PREFIX + 07 02000000 + 03 0100000000000000 + 03 0200000000000000`。

测试向量由 `tests/refactor_canonical.rs` 与 `tests/trace_context.rs` 等锁定完整字节与
标准 SHA-256 向量（空串、`"abc"`、`"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"`、
百万个 `a`）。
