# fh_data 技术设计文档

| 项 | 内容 |
|---|---|
| 文档名称 | fh_data 技术设计文档 |
| 版本 | v1.0 |
| 日期 | 2026-12-16 |
| 状态 | 草案 |
| 需求基线 | `docs/PRD.md` v2.0 |
| 关联文档 | `README.md`、FhBin 格式规范（待补充，本文章节 4 为设计草案） |

> 本文档回答"**如何实现** PRD 定义的需求"：数据结构、内存布局、格式布局、API 形态与关键算法。PRD 定义"**做什么**"，两者冲突时以 PRD 为准并修订本文档。FhBin 字节布局的**规范文本**以独立格式规范为唯一事实源，本文第 4 章描述其设计意图与校验流程。

---

## 1. 设计原则

1. **读写同构**：`Doc`（只读）、`DocMut`（可编辑）、`DocBuilder`（构造）共享同一套扁平节点表示，使 `freeze`、零拷贝编码、复用缓冲都退化为"移动向量"而非数据重排。
2. **热路径零抽象**：访问、查找、迭代、跳转只做数组下标与整数位运算，不经过迭代器适配层、不分配、不返回 `Result`。
3. **偏移而非指针**：文档内所有字符串/字节/键引用都是相对缓冲区的 `(off, len)` 偏移，不持有裸指针或引用。这使"文档拥有缓冲"与"文档借用缓冲"可以共用同一套节点表示，也避免自引用结构。
4. **正确性由构造保证，校验显式执行**：正常路径由不变量维护前置条件；解码与公开校验接口负责拒绝非法输入；恶意输入在任何路径都不 panic。
5. **性能以基准为准**：所有标注"热路径"的设计都对应第 8 章的指标；阈值类参数（键字典采样规则、对象索引/查重分档）沿用 EiData 同项目既定决策（见第 12 章），后续由基准复核，不随意改动。

## 2. 总体架构

单 crate，无强制第三方依赖（仅 `std`）；`serde` 为可选 feature，关闭时零额外依赖。

```text
src/
  lib.rs          公开根：重导出类型与函数
  error.rs        Error / ErrorCode / Result
  node.rs         Node 布局、ValueTag、flags、打包/解包辅助
  doc.rs          Doc<'a>、PrimaryBuf、导航与读取（NodeView）、子树编码/比较
  doc_mut.rs      DocMut、编辑操作、freeze/to_mut
  builder.rs      DocBuilder、缓冲复用、借出式写入
  index.rs        ObjectIndex（对象级哈希索引）
  path.rs         路径解析（点/方括号路径、RFC 6901 风格指针）
  num.rs          整数/浮点解析与格式化
  validate.rs     普通校验与严格校验
  fhbin/
    mod.rs        decode / decode_owned / encode 入口
    varint.rs     规范变长整数（编码、解码、最小性校验）
    encode.rs     FhBin 编码器
    decode.rs     FhBin 解码器
  serde/          feature = "serde"：Serialize / Deserialize 适配
tests/            集成与属性测试、畸形输入测试
benches/          基准（固定语料 + 输出 JSON 报告）
```

公开类型关系：

```text
Doc<'a> ── 只读，Send + Sync
  ├─ node(id) -> NodeView<'_>
  ├─ object_index(node) -> ObjectIndex<'_>
  └─ encode_fhbin() / validate()

DocMut ── 可编辑，拥有数据，Send
  ├─ 编辑 API（push / insert / insert_new / insert_at / remove / ...）
  ├─ as_doc() -> 只读视图（共享导航代码）
  └─ freeze() -> Doc<'static>（移动，不复制）

DocBuilder<'src> ── 只追加构造，可归还/复用缓冲
  └─ finish() -> Result<Doc<'src>>
```

导航、比较、编码等逻辑写成对内部只读视图（node slice + keys + 字节存储）的泛型函数，`Doc` 与 `DocMut::as_doc()` 共享同一份实现，避免语义漂移。

## 3. 核心数据结构

### 3.1 节点 `Node`（16 字节）

```rust
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Node {
    data:  u64,   // 8B：按 tag 解释（见下表）
    key:   u32,   // 4B：keys 表索引；非 Object 成员为 NO_KEY = u32::MAX
    tag:   u8,    // 1B：ValueTag（0..=7）
    flags: u8,    // 1B：标志位（见下）
    _pad:  u16,   // 2B：保留，必须为 0
}
```

`#[repr(C)]` + 8 字节对齐，`size_of::<Node>() == 16`，编译期断言。16 字节是性能与紧凑性的折中：连续遍历每字节可消费 16 字节缓存行内的 4 个节点；解码 200 M 节点/s 意味着约 5 ns/节点，写入一个 16 字节结构体可完全放进单次 store。

`data` 的打包方式：

| tag | 值 | `data` 解释 |
|---|---|---|
| 0 `Null` | 空值 | 0 |
| 1 `Bool` | 布尔 | 0 / 1 |
| 2 `Int` | `i64` | 按位存储的 `i64`（`as u64`） |
| 3 `Dec` | `f64` | `f64::to_bits()` 的 `u64` |
| 4 `Text` | UTF-8 文本 | `off: u32`（低 32 位）\| `len: u32`（高 32 位） |
| 5 `Bin` | 任意字节 | 同上 |
| 6 `Array` | 数组 | `child_count: u32`（低 32 位）\| `subtree_size: u32`（高 32 位） |
| 7 `Object` | 对象 | 同上 |

- `subtree_size` 为**含自身**的子树节点数（标量为 1，空容器为 1）。
- 标量与空容器不单独存 `subtree_size`，由 tag 直接推出为 1；`subtree_size()` 辅助函数统一读取。
- `child_count` 与 `subtree_size` 均为 `u32`：每节点 16 字节，4 GiB 文档的节点数远小于 `u32::MAX`。

`flags` 位定义：

| 位 | 名称 | 含义 |
|---|---|---|
| 0 | `TEXT_VALIDATED` | 该 Text 的字节已通过 UTF-8 校验（惰性校验的缓存） |
| 1 | `DATA_AUX` | 该节点的 Text/Bin 偏移指向 `aux` 缓冲而非主缓冲 |
| 2 | `KEY_AUX` | 该节点作为 Object 成员的键偏移指向 `aux` 缓冲 |
| 3..7 | 保留 | 必须为 0 |

### 3.2 键引用 `KeyRef`（8 字节）

```rust
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct KeyRef {
    off: u32,
    len: u32,
}
```

节点的 `key` 字段指向 `keys: Vec<KeyRef>` 的条目；键字节落在主缓冲或 `aux` 缓冲（由 `KEY_AUX` 决定）。`keys` 仅当文档含 Object 成员时才分配（"键等辅助数据按需分配"）。键为任意字节，不要求 UTF-8。

**键表不重编号**：删除或替换节点后，遗留的 `KeyRef` 保持原位不变（成为无引用项），避免更新所有节点中的 `key` 索引；`keys` 的清理/压缩只作为显式内存管理接口的一部分。

### 3.3 扁平前序布局与导航

节点按前序（DFS 先序）存于 `nodes` 连续数组，根恒为下标 0。关键不变量：

1. 任意下标的子树占据连续区间 `[i, i + subtree_size(i))`；
2. 容器的首个子节点恒为 `i + 1`（`child_count > 0` 时）；
3. 下一个兄弟节点为 `i + subtree_size(i)`；
4. `i + 1 .. i + subtree_size(i)` 恰好包含该容器的全部后裔；
5. 深度不超过 128。

导航全部是整数运算（不依赖额外指针）：

```text
first_child(i)   = i + 1                         (child_count > 0)
nth_child(i, n)  = 迭代 n 次 c = c + subtree_size(c)，起点 i+1
next_sibling(c)  = c + subtree_size(c)
subtree_end(i)   = i + subtree_size(i)
depth(i)         = 由路径查找时沿栈得到，不存储（每节点不花位数）
```

- **子树跳过**是 O(1)：一次读节点 + 一次加法（指标 ≤ 5 ns）。
- **小数组随机下标**是 O(i)：沿 `next_sibling` 跳 i 次（PRD 已声明不承诺 O(1)）。
- 不存父指针：路径查找/编辑从根下行时维护固定大小栈（深度上限 128，栈可放栈上），避免每节点 +4 字节并保持 `Doc` 不可变的简洁性。

### 3.4 只读文档 `Doc<'a>`

```rust
pub struct Doc<'a> {
    nodes: Vec<Node>,
    keys: Vec<KeyRef>,
    primary: PrimaryBuf<'a>,   // 主字节存储：借用的输入/源缓冲，或自有缓冲
    aux: Vec<u8>,              // 需复制数据时的内部独立缓冲（通常为空）
}

enum PrimaryBuf<'a> {
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
}
```

- **偏移自洽**：节点里只保存相对主/辅缓冲的 `u32` 偏移，不保存指针，因此 `Owned(Vec<u8>)` 变体不存在自引用问题——`decode_owned(Vec<u8>)` 把输入 `Vec` 直接移入 `primary`，节点偏移照旧有效，实现"接收自有缓冲的解码"无复制。
- **零拷贝**：`decode(&'a [u8])` 后所有 Text/Bin/键偏移都指向输入缓冲中的对应字节位置；`ByteBuf::Borrowed` 绑定输入生命周期 `'a`。
- `Doc` 不实现 `Clone`；`to_owned()` 把借用缓冲整体复制为自有 `Doc<'static>`；跨线程共享用 `Arc<Doc>`。
- `Doc` 自动满足 `Send + Sync`（仅含 `Vec`/`&[u8]`），不含 `Cell`/`Rc` 等内部可变状态。

**`NodeView<'d>`**：轻量 `Copy` 视图，内部为 `&'d Doc<'d>`（利用 `Doc<'a>` 对 `'a` 的协变，`Doc<'static>` 的引用也能缩短为 `'d`）+ `u32` 节点下标。所有读取方法都绑定文档生命周期：

```rust
#[derive(Clone, Copy)]
pub struct NodeView<'d> { doc: &'d Doc<'d>, id: u32 }
```

读方法：`is_null() / as_bool() -> Option<bool> / as_i64() -> Option<i64> / as_f64() -> Option<f64> / as_str() -> Option<&str> / as_bytes() -> Result<&[u8], Error> / as_str_raw_bytes() -> &[u8] / as_array() -> Option<...> / as_object() -> Option<...> / len() / get_key(&self, key: &[u8]) -> Option<NodeView> / get_index(&self, i: usize) -> Option<NodeView> / iter() / entries() / get_path(...) / pointer(...) / subtree_end() ...`。

- `as_str()` 是唯一允许返回 `&str` 的入口：未校验时先做 UTF-8 校验（失败返回 `InvalidUtf8`），不通过的话不泄出 `&str`；原始字节始终可由 `as_str_raw_bytes()` 访问。
- 越界/类型不符的访问返回 `None` 或约定默认值（`get_i64()` 返回 0 等便捷接口），不 panic。
- 遍历接口 `entries()` 产出 `(&[u8] key, NodeView)`，键保留原始字节，不要求 UTF-8。

### 3.5 可变文档 `DocMut`

```rust
pub struct DocMut {
    nodes: Vec<Node>,
    keys: Vec<KeyRef>,
    buf: Vec<u8>,        // 自有单一缓冲，所有 Text/Bin/键都写入这里
}
```

- 复用与 `Doc` 完全相同的 `Node`/`KeyRef` 布局，只是字节存储固定为自有 `Vec<u8>`（`DATA_AUX`/`KEY_AUX` 恒为 0）。
- `DocMut: Send`（不实现 `Sync`）；拥有数据，不借用任何外部缓冲。
- `freeze(self) -> Doc<'static>`：直接把三个 `Vec` 移入 `Doc` 的 `nodes`/`keys`/`primary::Owned`，**无复制、无重排、无重新编码**；产出满足全部不变量。
- 写入时把新字节追加到 `buf` 尾部；被删除/替换的旧字节暂留在缓冲中（占位垃圾），由显式 `DocMut::compact()` 在非热路径清理（与 EiData 一致：`take`/替换立即搬移节点，不留下不可达节点，只压缩 blob 死字节）。
- 只读访问通过 `DocMut::as_doc(&self) -> DocView<'_>` 提供一个轻量借用视图：`DocView<'d>` 只借用 `&'d [Node]`、`&'d [KeyRef]` 与 `&'d [u8]`，对外暴露与 `Doc` 相同的只读方法（节点视图 `NodeView<'d>`、路径、索引等），与 `Doc` 共用同一套导航/比较/路径实现。

编辑算法（详见 6.2）：

- 查找目标（父子栈）后，在 `nodes` 中按前序位置插入/删除连续区间（`Vec::insert`/`Vec::drain` 语义），并沿父栈更新所有祖先的 `child_count` / `subtree_size`。
- 操作非法（键不存在、下标越界、类型不符、深度超限）先完成全部可失败检查再改动，失败时原文档状态不变。

### 3.6 追加式构造器 `DocBuilder`

```rust
pub struct DocBuilder<'src> {
    nodes: Vec<Node>,
    keys: Vec<KeyRef>,
    aux: Vec<u8>,              // 已复制字节（owned）
    source: Option<&'src [u8]>,// 借出式写入绑定的外部源缓冲
    stack: [OpenFrame; 128],   // 栈上固定深度栈，不分配
    top: u8,
    pending_key: Option<PendingKey>,
    depth_limit_ok: bool,
}

struct OpenFrame { idx: u32, child_count: u32, is_object: bool }
```

- 构造流程只追加：`begin_object()/end_object()`、`begin_array()/end_array()`、`key(&[u8])`、`null()/bool()/int()/dec()/str()/bytes()`。每写入一个节点即追加到 `nodes` 末尾，并把当前打开容器的 `child_count` 加一；`end_*` 时用 `nodes.len() - frame.idx` 回填该容器的 `subtree_size` 与 `child_count`（容器节点在 `begin_*` 时占位写入，结束时原地修改）。
- 无逐节点临时容器、无逐键堆分配（`key()` 只记录待定键，写入下一个节点时登记 `KeyRef`）。栈为 `[OpenFrame; 128]` 的栈上数组，构造器本身无嵌套堆分配。
- **非法状态**：`end_*` 与当前容器类型不符、未 `finish` 时仍有打开容器、`key()` 后未跟节点即结束/关闭、深度超限，均返回 `Error`，不 panic。
- **不做键唯一性检查**（与 EiData 一致，保持构造热路径零查重开销）；重复键可用 `validate_strict()` 检出，文档须提示。
- **借出式写入**：调用方先绑定源缓冲（`DocBuilder::with_source(&'src [u8])` 或 `borrow(source)`），`str_borrowed(&'src [u8])` / `bytes_borrowed(&'src [u8])` 校验入参切片落在源缓冲范围内（起止指针相减得偏移），只登记 `(off, len)` 而不复制。`finish()` 时若绑定了源缓冲，产出 `primary = Borrowed(source)` 的 `Doc<'src>`；普通 owned 写入则产出 `primary = Owned(aux)`。若同时存在借出与 copied 数据，copied 数据放 `aux` 并由 `DATA_AUX`/`KEY_AUX` 选择（见 3.1）。
- **缓冲复用**：`DocBuilder` 暴露 `reset()`（清空保留容量）与 `recycle(doc)`（接收归还的 `Doc`/`DocMut` 向量与缓冲，清空复用）。`DocMut::into_builder()`、缓存的 builder 循环"构造 → 使用 → 复用"不重复分配（指标：复用模式 ≥ 15 M 对象/s）。

## 4. FhBin 格式设计（草案）

> 规范性的字节定义以 FhBin 格式规范为准；本章给出设计约束、布局骨架与校验算法，足以指导实现。

### 4.1 设计目标

- **单遍解码**：解码器一次线性扫描即可建立节点表，无需两遍或随机跳转。
- **确定性输出**：同一文档编码字节唯一；变长整数只用最短形式；键字典决策由确定性采样规则决定；`Dec` 按 IEEE-754 位型原样编码（不规范化 NaN，`-0.0` 保留符号位）。
- **零拷贝**：Text/Bin/键的字节在输入中连续存放，节点只需记录相对输入的绝对偏移与长度。
- **健壮解码**：所有读取带边界检查；堆分配有界（PRD 6.3：≤ 4 次）；深度用栈上定长栈校验。

### 4.2 总体布局

小端。所有多字节整数小端；"varint"为无符号 LEB128（每字节低 7 位数据 + 最高位续位，**必须最短**，超过 10 字节或非最短形式拒绝）。

```text
+--------------------+
| Header (24 B)      |
+--------------------+
| Node stream        |  node_len 字节（紧接头部）
+--------------------+
| Key dictionary     |  dict_len 字节（仅 KEY_DICT 标志时存在，可为 0）
+--------------------+
| Extra segment      |  extra_len 字节（仅 EXTRA 标志时存在，可为 0）
+--------------------+
```

Header 布局（24 字节）：

| 偏移 | 大小 | 字段 | 说明 |
|---:|---:|---|---|
| 0 | 4 | `magic` | ASCII `"FHB1"` |
| 4 | 1 | `version` | 当前为 `1`；其它值报 `UnsupportedVersion` |
| 5 | 1 | `flags` | bit0 `KEY_DICT`；bit1 `EXTRA`；其余位必须为 0（否则拒绝） |
| 6 | 2 | `reserved` | 必须为 0（否则拒绝） |
| 8 | 4 | `total_len` | 文档总字节数（含头部），u32 LE |
| 12 | 4 | `node_len` | 节点流字节数 |
| 16 | 4 | `dict_len` | 键字典字节数 |
| 20 | 4 | `extra_len` | 附加段字节数 |

不变量（解码必校验）：`total_len == 24 + node_len + dict_len + extra_len`，且均不超过 `u32::MAX`（即单文档 ≤ 4 GiB - 1 字节）；`KEY_DICT` 置位当且仅当 `dict_len > 0`；`EXTRA` 置位当且仅当 `extra_len > 0`。**尾数据不存在**：输入切片必须恰好是一个文档（`total_len == input.len()`，读取结束位置严格等于 `total_len`），头部声明之外的任何字节都报错；流式/拼接场景由调用方按 `total_len` 自行切分后传入。

### 4.3 节点流语法

节点流从前序根节点开始，按前序语法递归展开：

```text
node      := tag payload
tag 0x00  := Null
tag 0x01  := Bool(false)           -- 布尔无负载
tag 0x02  := Bool(true)
tag 0x03  := Int    payload=zigzag_varint(i64)
tag 0x04  := Dec    payload=u64 LE（IEEE-754 位型原样，不规范化）
tag 0x05  := Text   payload=varint(len) suffix(len)   -- 字节直接跟在流中
tag 0x06  := Bin    payload=varint(len) suffix(len)
tag 0x07  := Array  payload=varint(child_count) node*
tag 0x08  := Object payload=varint(child_count) member*
member    := keyref node
keyref    := (无 KEY_DICT) varint(len) suffix(len)
           | (有 KEY_DICT) varint(dict_index)
```

- `tag` 仅取 `0x00..=0x08`，其余为错误。每个节点恰好产生一个 `Node`。
- `suffix(len)` 为 `len` 个原始字节；解码时节点表记录的偏移就是输入缓冲中该字节的绝对偏移，Text/Bin/键字节**零拷贝**指向输入。
- **整数**：`zigzag(i64) = (i << 1) ^ (i >> 63)` 后按 u64 varint；小绝对值 1–2 字节。
- **浮点**：按 `to_bits()` 写 8 字节小端，**位型原样保留**：`-0.0` 的符号位、`NaN` 的位型、`±Inf` 均不做规范化，编码/解码逐位往返；比较规则（`-0.0 == +0.0`、NaN 视为相等）见 6.7，不影响编码的位级忠实。
- **长度**：`len` 为 u32（最多 4 GiB - 1）；原文中单个字符串长度须 ≤ 文档总长。

节点流中各类型嵌入的 `Text`/`Bin`/键字节是天然连续的，因此解码器可把整个输入作为主缓冲，直接复用偏移——不需要单独的字符串段，也无需在解码时复制。

### 4.4 键字典与附加段

- **键字典**（按需启用，决策同 EiData 项目）：
  - 启用时字典段为 `varint(entry_count) (varint(len) suffix(len))*`，`dict_index` 为条目下标，按**首次出现顺序**分配（保证确定性）。
  - **采样判定规则**：编码前采样文档前 **48 个成员键**，用 FNV-1a 哈希判断是否出现重复——
    - `node_count < 128` → 直接内联（文档太小，字典头占比不划算）；
    - 采样出现重复 → 启用 `KEY_DICT`，成员写 `varint(dict_index)`；
    - 采样全部互异 → 退回**内联**（成员写 `varint(len) + bytes`），避免"每个成员一次哈希插入"的纯开销。
    - 采样只比较哈希，假阳性只会多用字典，不影响正确性；解码器必须同时支持两种形态，因此判定规则可随实现演进。
  - **单遍编码布局**：字典段位于节点流之后，头部 `node_len` 给出其偏移 `24 + node_len`；编码边写节点流边分配/追加字典条目（写进独立的 dict 缓冲），结束后拼到节点流尾部并回填头部，无需预扫描全部键（参考项目实测：全量预扫描统计去重比采样慢约 60%）。
  - 参考项目实测理由：重复键语料（`config_1m`）仍走字典，体积 0.574×；互异键语料（`strings_1m`）退回内联后编码 1.6 → 7.8 GB/s、体积 0.866×。无重复键文档不付字典开销（PRD FR-01.7）。
- **附加段**：头部声明的可选不透明字节区，长度严格校验、不参与节点寻址。沿用 EiData 版本演进规则（新增可选段用 flags 标记 + 长度前缀，旧实现按长度跳过）：当前版本**规范编码器永不产生非空附加段**（`EXTRA` 恒为 0、`extra_len` 恒为 0）；解码器遇到 `EXTRA` 置位时按 `extra_len` 校验边界后整段跳过、不解释内容，未知 flag 位仍必须为 0。

### 4.5 解码流程与校验

解码是单遍迭代扫描，不递归（深 128 用定长栈，避免恶意输入导致递归栈溢出）：

1. **头部校验**：长度 ≥ 24；`magic` 正确；`version == 1`；`flags` 无未知位；`reserved == 0`；`total_len == input.len()`（输入切片必须恰好是一个文档，头部声明之外的字节一律视为多余尾数据并拒绝）；各区段偏移/长度按 `total_len` 累加无溢出。
2. **字典解析**（若 `KEY_DICT`）：字典段位于节点流之后，偏移 `24 + node_len` 由头部给出（可先于节点流随机访问，与 EiData 的 `dict_off` 定位方式一致）；读 `entry_count`，逐条读 `len + bytes`，登记为输入缓冲中的偏移区间 `Vec<KeyRef>`；校验条目数、长度不越出字典段。
3. **节点流扫描**：维护固定栈 `StackFrame { node_idx: u32, remaining: u32, is_object: bool }`（栈深 ≤ 128，满栈再开容器即 `DepthLimit`）。每读一个节点：
   - 在 `nodes` 末尾追加 `Node`；
   - 若父为 Object，先读 `keyref`：无字典时 `len + bytes` 的绝对偏移成为该节点的 `KeyRef`（键字节在输入流内）；有字典时 `dict_index` 取已解析 `KeyRef`；越界索引报错；
   - 读 tag 与负载，读取时全部用剩余长度做边界检查（含 varint 最少字节数、`len` 与剩余字节比较）；
   - Array/Object 弹入新栈帧；标量则消费父帧计数；
   - 帧 `remaining == 0` 时弹栈，循环直至根栈帧完成。
4. **唯一性与规范化检查**：
   - **键唯一性**：每个 Object 的成员键在容器内必须唯一。分档规则同 EiData：成员数 ≤ 32 线性两两比较（先比长度再 `memcmp`）；> 32 用 FNV-1a 哈希 + 排序 + 相邻 `memcmp` 确认，O(m log m)，不得出现 O(m²)（参考项目宽对象 1 万键由 76.6 ms 降至 0.4 ms）。重复则 `DuplicateKey`。
   - varint 必须最短形式（拒绝过长编码，保证同一逻辑值只有一种字节表示）。
   - 节点流结束位置必须恰为 `24 + node_len`，栈必须正好清空（单根、无孤儿、无截断）。
5. **构造 `Doc`**：`nodes`、`keys`、`primary = Borrowed(input)`；完成。

分配预算（PRD 6.3：≤ 4 次）：`nodes` 一次、`keys` 至多一次、字典 `Vec` 至多一次、宽对象唯一性临时缓冲（FNV-1a 哈希排序 scratch）至多一次（用可复用 scratch 时实际更少）。不分配任何字符串副本。

`decode_owned(Vec<u8>)`：同上流程，结束后将输入 `Vec` 移入 `primary = Owned`，偏移不变（偏移而非指针，见 3.4）。

### 4.6 编码流程

1. 文档由构造/解码保证不变量（可选调试校验）；检查总输出大小 ≤ `u32::MAX`。
2. **采样判定字典**：按 4.4 规则采样前 48 个成员键（FNV-1a 哈希判重），且 `node_count < 128` 时直接内联；不做全量预扫描。
3. 写入占位头部，写节点流：前序遍历 `nodes`，按 tag 写记录；Text 先确认已通过 UTF-8 校验（`TEXT_VALIDATED` 为真则跳过，否则现场校验；失败返回 `InvalidUtf8`），再写 `varint(len)+bytes`；容器写 `child_count`。成员节点前写键引用：启用字典时首次出现的键分配 `dict_index` 并把 `(len, bytes)` 追加进独立 dict 缓冲，成员写 `varint(dict_index)`；否则内联 `varint(len)+bytes`。
4. 将 dict 缓冲追加到节点流之后（`dict_len` 区段），再回填头部各字段（`node_len`、`dict_len`、`total_len`、flags）；截断/复用输出缓冲。输出缓冲可复用：`encode_fhbin_into(&mut Vec<u8>)` 清空保留容量（FR-01 性能要求）。
5. 编码结果确定：无随机、无 hash 顺序影响（键字典顺序为首次出现顺序，非哈希序）。

子节点子树编码（FR-02.4）：对 `NodeView` 执行同样的编码但以该节点为根、重新生成独立 FhBin 文档；其偏移仍指向同一底层缓冲，因此无需先克隆子树。

### 4.7 零拷贝与所有权对应关系

| 场景 | `primary` | `aux` | 拷贝内容 |
|---|---|---|---|
| `decode(&'a [u8])` | `Borrowed(input)` | 空 | 仅节点表/键表（结构数组） |
| `decode_owned(Vec<u8>)` | `Owned(input)` | 空 | 仅节点表/键表 |
| `DocBuilder::with_source(src)` + 全借出写入 | `Borrowed(src)` | 空（或仅复制项） | 节点表/键表 |
| `DocBuilder` 普通写入 / `DocMut` | `Owned` | 空 | 字节复制进自有缓冲 |
| `Doc::to_owned()` | `Owned` | 复制 | 整体复制 |

## 5. 公开 API 设计要点

```rust
// 错误
pub struct Error { /* ErrorCode + pos(u32) + aux(u32) */ }   // Copy, 无堆分配
impl Error {
    pub fn code(&self) -> ErrorCode;
    pub fn position(&self) -> Option<usize>;
    pub fn new(code: ErrorCode, pos: u32) -> Self;            // 可复用构造
    pub fn decode(pos: u32) -> Self; // 等便捷构造
}
pub enum ErrorCode { /* non_exhaustive */ InvalidHeader, UnsupportedVersion, Truncated,
    UnexpectedEof, InvalidTag, InvalidVarint, LengthOverflow, LimitExceeded, DepthLimit,
    DuplicateKey, InvalidStructure, InvalidUtf8, ParseIntOverflow, /* 数值、编辑、访问… */ }

// FhBin
pub fn decode(input: &[u8]) -> Result<Doc<'_>, Error>;
pub fn decode_owned(input: Vec<u8>) -> Result<Doc<'static>, Error>;
impl Doc<'_> {
    pub fn encode_fhbin(&self) -> Result<Vec<u8>, Error>;
    pub fn encode_fhbin_into(&self, out: &mut Vec<u8>) -> Result<(), Error>;
}

// 访问
impl Doc<'_> {
    pub fn node(&self, id: NodeId) -> NodeView<'_>;
    pub fn root(&self) -> NodeView<'_>;
    pub fn get_path(&self, path: &str) -> Option<NodeView<'_>>;   // "a.b[2]"
    pub fn pointer(&self, ptr: &str) -> Option<NodeView<'_>>;     // "/a/b/2" RFC 6901 风格
    pub fn object_index(&self, node: NodeId) -> Option<ObjectIndex<'_>>;
    pub fn validate(&self) -> Result<(), Error>;
    pub fn validate_strict(&self) -> Result<(), Error>;
    pub fn to_owned(&self) -> Doc<'static>;
    pub fn to_mut(&self) -> Result<DocMut, Error>;           // 深拷贝；非法 UTF-8 文本/键返回 InvalidUtf8
    pub fn to_mut_shallow(&self) -> Result<DocMut, Error>;   // 浅拷贝：标量复制，容器复制为空容器
    pub fn build_indexes(&self, min_members: usize) -> ObjectIndexes<'_>;
    pub fn into_builder(self) -> DocBuilder<'static>;        // 归还缓冲（owned 文档）
}

// 可变文档
impl DocMut {
    pub fn null() / bool(b) / int(i) / dec(f) / empty_array() / empty_object();
    pub fn push(&mut self, parent: NodeId, value: Value) -> Result<NodeId, Error>;
    pub fn insert_at(&mut self, parent: NodeId, pos: usize, value: Value) -> Result<(), Error>;
    pub fn insert(&mut self, object: NodeId, key: &[u8], value: Value) -> Result<(), Error>;       // upsert
    pub fn insert_new(&mut self, object: NodeId, key: &[u8], value: Value) -> Result<(), Error>;   // 冲突报错不改容器
    pub fn remove(&mut self, parent: NodeId, pos: usize) -> Result<(), Error>;
    pub fn remove_key(&mut self, object: NodeId, key: &[u8]) -> Result<(), Error>;
    pub fn take(&mut self, parent: NodeId, pos: usize) -> Result<Value, Error>;
    pub fn take_key(&mut self, object: NodeId, key: &[u8]) -> Result<Value, Error>;
    pub fn set_path(&mut self, path: &str, value: Value) -> Result<(), Error>;
    pub fn as_doc(&self) -> DocView<'_>;   // 只读借用视图（与 Doc 共用导航/读取实现）
    pub fn freeze(self) -> Doc<'static>;
    pub fn compact(&mut self);             // 压缩遗留 blob 字节（归还/替换后产生的死字节）
    pub fn into_builder(self) -> DocBuilder<'static>;  // 归还缓冲，零分配复用
}

// 构造器
impl<'src> DocBuilder<'src> {
    pub fn new() -> DocBuilder<'static>;
    pub fn with_source(source: &'src [u8]) -> DocBuilder<'src>;
    pub fn begin_array(&mut self) -> Result<(), Error>;
    pub fn end_array(&mut self) -> Result<(), Error>;
    pub fn begin_object(&mut self) -> Result<(), Error>;
    pub fn end_object(&mut self) -> Result<(), Error>;
    pub fn key(&mut self, key: &[u8]) -> Result<(), Error>;
    pub fn null(&mut self) -> Result<(), Error>;
    pub fn bool(&mut self, v: bool) -> Result<(), Error>;
    pub fn int(&mut self, v: i64) -> Result<(), Error>;
    pub fn dec(&mut self, v: f64) -> Result<(), Error>;
    pub fn str(&mut self, s: &str) -> Result<(), Error>;
    pub fn bytes(&mut self, b: &[u8]) -> Result<(), Error>;
    pub fn str_borrowed(&mut self, s: &'src [u8]) -> Result<(), Error>;   // ≤ 'src，须在 source 内
    pub fn bytes_borrowed(&mut self, b: &'src [u8]) -> Result<(), Error>;
    pub fn finish(self) -> Result<Doc<'src>, Error>;
    pub fn reset(&mut self);
    pub fn recycle(&mut self, doc: Doc<'static>);
    pub fn recycle_mut(&mut self, doc: DocMut);
}

// 对象索引
pub struct ObjectIndex<'d> { /* 开放寻址哈希表：key 哈希 -> 节点下标 */ }
impl<'d> ObjectIndex<'d> {
    pub fn get(&self, key: &[u8]) -> Option<NodeId>;
    pub fn contains(&self, key: &[u8]) -> bool;
}
pub struct ObjectIndexes<'d> { /* 一次性为成员数 ≥ min_members 的多个对象建索引 */ }
impl<'d> ObjectIndexes<'d> {
    pub fn get(&self, object: NodeId, key: &[u8]) -> Option<NodeId>;  // 未建索引的对象回退线性
}
```

API 细节约定：

- 路径访问：点分路径 `a.b[2]` 的键段按字面字节（不含 `.`/`[` 的键直接匹配，不支持转义）；指针风格 `pointer()` 用 RFC 6901（`/a/b/2`、`~0`→`~`、`~1`→`/`，数字段按数组下标优先），两者都不分配内存、从左到右单遍解析。
- `Value` 为写入用的临时值枚举（`Null/Bool/Int/Dec/Text(&str)/TextBytes/Bytes/Array/Object` 或内部借用），也可接受 `DocBuilder` 产出的子树；设计上编辑接口接收 `impl Into<Value>`，避免每个写入强制分配。
- `ObjectIndex` 由用户显式构建并借用 `&'d Doc`（生命周期绑定文档，PRD FR-02.5）；`Doc` 本身不可变且无内部可变缓存，不自动建表。构建 O(k)，查找 O(1)；哈希为 FNV-1a、固定种子（不依赖随机种子，满足 G5）。查找阈值同 EiData：**≤ 8 成员线性；> 8 成员若已建索引走哈希，否则仍线性**；`build_indexes(min_members)` 为一次性为多个对象建索引的便捷入口。
- `Doc`/`NodeView` 只实现 `PartialEq`（不实现 `Eq`），比较语义见 6.7。
- **`to_mut` / `to_mut_shallow` 语义（同 EiData 决策）**：`to_mut()` 为显式深拷贝，复杂度 O(节点 + 字节)，文档与命名须体现成本；文本或键不是合法 UTF-8 时返回 `Err(InvalidUtf8)`，不做 `from_utf8_lossy` 静默替换（不可逆改写）。`to_mut_shallow()` 复制标量值，容器复制为**空容器**（不递归复制子节点，对应浅拷贝语义）。
- **`DocBuilder` 不做键唯一性检查**（与 EiData 一致，降低构造热路径成本）；唯一性由 `validate_strict()` 检出，文档须提示。`DocMut` 的 `insert`/`insert_new` 仍维持容器内键唯一。
- serde（FR-08）：`Serialize` 直接遍历节点；`Deserialize` 用 `DocBuilder` 构造（可借用 `&'de str` 的零拷贝路径通过 `visit_borrowed_str`/`visit_borrowed_bytes` 走借出式写入），产出 owned 文档（借用输入则生命周期绑定输入）；对象保持输入顺序；字节串走 `visit_bytes`；在文本格式中的有损表示写入文档说明。

## 6. 关键算法

### 6.1 对象键查找

- **小对象（≤ 8 成员）**：线性扫描 children，逐个比较查询键与节点的 `KeyRef` 字节。8 成员对象目标 ≤ 25 ns（已实测 7.0 ns/次）。比较先用长度过滤再 `memcmp`。
- **大对象（> 8 成员）**：`ObjectIndex`——显式构建的开放寻址表，建表时对每个键用 FNV-1a 哈希找桶；查询时哈希查询键，桶内按 (hash, 字节) 比较。无堆分配于查询热路径（`ObjectIndex` 自身拥有表）。未建索引时 `get_key` 仍线性查找（`build_indexes(min_members)` 可批量建表）。
- **`insert`/`insert_new` 键去重**：与解码唯一性检查同分档（决策同 EiData）——成员数 ≤ 32 线性检查（先比长度）；> 32 使用 FNV-1a 哈希集合/排序查重（O(m log m)），避免 O(m²)；重复判断以字节 `memcmp` 兜底。
- 键表不重编号（3.2），因此删除成员无需改任何 `Node.key`。

### 6.2 编辑操作

定位：`find_child(parent, pos)` 沿 `next_sibling` 走 O(pos)；`find_key(object, key)` 线性或哈希。路径编辑先解析路径并沿栈下行，同时记录祖先节点下标栈（深度 ≤ 128，栈上数组），用于回写 `subtree_size`/`child_count`。

- **插入子树**（数组 `insert_at` / 对象新增键）：新节点序列长度 s（含根，及其全部后裔）插入到父容器的子区间内指定前序位置；`nodes.drain/insert` 平移 O(n)（或尾部追加 O(1) 当插入位置是容器末尾或根数组末尾——常见构造场景）；随后沿祖先栈 `subtree_size += s`、`child_count += 1`。新增字节追加到 `buf` 尾部，`KeyRef` 追加到 `keys` 尾部并有新节点 `key` 指向它。
- **删除**（`remove`/`remove_key`):找到子树区间 `[i, i+size)`，`nodes.drain` 移除，`child_count -= 1`，祖先 `subtree_size -= size`；保持相对顺序、不留空洞、不留不可达节点（整棵子树移除，PRD BR-02）；遗留 `KeyRef` 条目无害。
- **upsert（`insert`）**：键存在则先计算旧子树大小 size_old，原地以新值替换：新值子树 size_new 与旧值等长时可直接覆盖节点区间；否则 drain 旧区间/insert 新区间并调整祖先 `subtree_size += size_new - size_old`，`child_count` 不变，键顺序不变（BR-01/BR-12）。
- **`take`/`take_key`**：移除子树并返回其值的 owned 副本（`Value`），避免借用 `mut` 文档内部的引用。
- **原子性**：能前置检查的（存在性、类型、下标、深度）在修改前全部检查；内部不变量操作不失败。错误返回时原状态不变。
- **深度与规模**：插入前沿祖先栈计算当前深度，新子树深度不得使总深度超过 128；`nodes.len()` 与缓冲上限检查后返回 `LimitExceeded`。

复杂度：单次编辑 O(深度 + 被移动的节点数)；典型小文档足够快；大文档中部的频繁插入/删除 O(n) 是扁平前序布局的固有代价，符合 PRD 6.1 不做"固定内部布局细节"约束，必要时可通过构造器重建。

### 6.3 `freeze` / `to_mut` / `to_mut_shallow`

- `DocMut::freeze(self)`：字段移动进 `Doc`，无复制无重排，产出全不变量满足；固定 3 次分配来源（nodes/keys/blob）在构造阶段发生，freeze 本身不新增分配。`DocMut::compact()` 可压缩归还/替换后遗留的 blob 字节（节点表中已无不可达节点）。
- `Doc::to_owned()`：复制节点表、键表与主/辅缓冲（整体备份），返回 `Doc<'static>`。
- **`Doc::to_mut()`（深拷贝，决策同 EiData）**：按先序复制节点表，并把所有 Text/Bin/键字节复制进自有 `buf`，O(节点 + 字节)，与源缓冲是否借用无关；文本或键非法 UTF-8 时返回 `Err(InvalidUtf8)`（不做 lossy 替换，避免静默改值）。
- **`Doc::to_mut_shallow()`（浅拷贝，决策同 EiData）**：复制标量值，容器复制为**空容器**（不递归复制子节点），同样返回 `Result`（非法 UTF-8 报错）。这对应 PRD "深拷贝与浅拷贝转换"的两种语义。
- **不提供 `into_mut` 移动式转换**：跨表示移动会破坏借用语义，复用走 `DocMut::into_builder()` / `DocBuilder` 的缓冲归还接口。

### 6.4 校验接口

- **普通校验 `validate`**：检查内部结构不变量——根存在且为节点 0；每个容器的 `child_count` 与 `subtree_size` 与前序结构一致；节点下标、`subtree_size` 不越界；子区间不重叠无空洞；所有 Text/Bin/Key 偏移在对应缓冲范围内；`key` 索引有效；深度 ≤ 128；`flags` 保留位为 0；节点数 ≤ `u32::MAX`。O(n)、无分配。
- **严格校验 `validate_strict`**：在普通校验上追加——每个 Text 字节合法 UTF-8（只检查，不修改 `Doc`、不写缓存）、每个 Object 内键唯一（大对象用哈希，复杂度 O(n) 均摊）、键表无未引用条目（可选报告）；对恶意构造的文档同样无 panic。

### 6.5 UTF-8 惰性校验

- `Text` 存储时不做校验（解码、构造都允许暂存非法序列），满足零拷贝与吞吐。
- `as_str()` 每次调用时执行 `core::str::from_utf8` 校验：失败返回 `InvalidUtf8`，原始字节始终可通过 `as_str_raw_bytes()` 获取。
- **校验位缓存的设计取舍**：`Doc` 不可变且要求 `Sync`，无法在 `as_str()` 时写回校验缓存（内部可变性会破坏 `Sync` 且污染只读访问）。因此：
  - `TEXT_VALIDATED` 只在可写阶段（`DocMut`/`DocBuilder`/解码校验缓存策略）设置；
  - 只读 `Doc` 不做缓存，`as_str()` 每次校验；若调用方需要重复访问，可先执行 `validate_strict` 确认整份文档合法，再自行按需访问；
  - 解码器不做 UTF-8 校验（PRD 允许惰性），所以解码得到的 `Doc` 初始不带 `TEXT_VALIDATED`。
- `encode` 前对 Text 做校验（输出前强制校验）：若 `TEXT_VALIDATED` 已置则跳过，否则校验失败返回 `InvalidUtf8`（只读 `Doc` 不写回标志）。

### 6.6 数值处理

- **`Int`（i64）**：解析按字节手动扫描（无分配、无 String）：符号、数字累加用 `checked_mul/checked_add`，越界返回 `ParseIntOverflow`（覆盖 `i64::MIN/MAX` 边界）。FhBin 的 zigzag varint 覆盖 `i64` 全范围。
- **`Dec`（f64）**：解析用 Rust `core` 的 `str::parse::<f64>()`（正确舍入）；输出用核心最短往返格式化（`Display` 最短且可往返，BR-07），不分配（写进调用方缓冲）或使用栈上缓冲；`-0.0` 保留符号位。
- **非有限值与下溢（决策同 EiData）**：
  - **数字解析拒绝非有限结果**：`1e999` 等解析为 `±inf` 的文本返回 `NumberOutOfRange`（与参考项目一致，不再静默存为 `Dec(inf)`）；下溢为 `0` 但有效数字非零（如 `1e-400`）同样返回 `NumberOutOfRange`（丢精度拒绝）。
  - **值模型与 FhBin 保留位型**：`DocMut::dec(f64)` / 构造器允许任意 `f64`（含 `NaN`、`±Inf`），FhBin 按 IEEE-754 位型 8 字节小端原样编码，不规范化 NaN（见 4.3）；`-0.0` 符号位保留。
  - **文本化输出约定**：`NaN` / `±Inf` 在文本输出中映射为 `null`（与 EiData 的 BR-20 一致）；有限值走最短往返格式化。若未来提供文本格式适配，沿用该规则。
- 类型不匹配：转换接口返回 `None`，便捷取值返回约定默认值（0/0.0/false）。`as_i64()` 对超出 i64 范围的 `Dec` 按浮点饱和语义处理（如 `1e300` → `i64::MAX`、`NaN` → `0`，同 EiData）。

### 6.7 比较与哈希

- 类型不同即不相等（BR-05）。
- `Text`/`Bin` 按字节比较；`Array` 顺序敏感；`Object` 默认顺序无关（按成员集合比较），`eq_ordered` 要求顺序一致。
- **`Dec` 比较（决策同 EiData）**：**精确比较**——`a == b || (a.is_nan() && b.is_nan())`（IEEE `==` 使 `-0.0 == +0.0`；NaN 视为相等以保证 `PartialEq` 自反）。不再使用 `EPSILON`/相对误差容差（容差相等不满足传递性，无法满足等价关系与哈希一致性）；`Doc`/`NodeView` 只实现 `PartialEq`，**不实现 `Eq`**（沿用 EiData 在代码审查中的处理）。PRD FR-04.2 中"按相对误差规则"的措辞需相应修订为精确比较。
- 哈希实现（与上述相等语义一致，FR-04.4）：编解码器一致、无堆分配；对 `Dec` 先规范化（`-0.0` → `+0.0`、任意 NaN → 固定位型）再哈希，保证 `-0.0`/`+0.0` 哈希相同、所有 NaN 哈希相同；`Object` 顺序无关哈希按成员哈希组合去序（异或累加 + 成员数混合，避免排序分配），`Hash for NodeView` 与 `eq` 一致；字符串/键哈希用确定性 FNV-1a 风格（不引入外部 crate，种子固定）。

## 7. 错误模型与安全边界

- `Error` 为 `Copy` 的轻量结构（`ErrorCode` + `pos: u32` + 可选辅助字段），不含 `String`/`Box`；`Display` 时才根据 code/pos 生成详细文本，热路径不构造消息。`ErrorCode` 标记 `#[non_exhaustive]` 以支持未来扩展（FR-06：可扩展枚举；注意对下游 match 的约束会在格式规范中说明）。提供公开构造函数支持自定义格式复用/集成。
- **无 panic 保证**：所有面向输入的 API（decode、validate、路径解析、数值解析、serde）对任意字节输入只返回 `Result`/`Option`；内部索引访问使用 `get` 并转换为错误，或使用已由前置不变量保证的受检路径；`unsafe` 仅在内部必要处使用且需安全证明（公开 API 不得要求调用方 `unsafe`）；实际上计划纯安全 Rust 实现。
- **算术安全**：所有偏移/长度加法用 `u64`/checked 运算，防止 u32 回绕导致越界；所有切片索引前校验范围。
- **资源边界**：解码、校验、遍历对内存用量的上界与输入成线性（节点数 ≤ 输入字节数）；深度栈定长 128；变长整数最多 10 字节；无无限循环（所有循环前进至少 1 字节或栈帧出栈）。
- 大端目标：编译期 `#[cfg(target_endian = "big")] compile_error!(...)`。

## 8. 性能设计要点与指标映射

### 8.1 热路径技术与对应目标

| 操作 | 关键设计 | PRD 6.2 指标 |
|---|---|---|
| FhBin 编码 | 单遍前序写、顺序写缓冲、字符串直接 `memcpy`、缓冲复用输出、键字典仅采样前 48 个成员键（FNV-1a，不做全量预扫描）、长度回填不二次扫描 | ≥ 1.0 / 2.0 GB/s |
| FhBin 解码 | 单遍线性扫描、写入 16B 节点、无 UTF-8 校验、固定栈、≤4 分配、尽量少分支（tag 查表/窄类型） | ≥ 200 M 节点/s；数据 ≥ 2.4 GB/s；目标 250 M |
| 对象键查找（8 成员） | 连续 `nodes` + `keys` 内联、长度先行过滤、短键 `memcmp` | ≤ 25 / 12 ns |
| 大对象键查找 | `ObjectIndex` 哈希表、O(1) 均摊 | ≤ 80 / 40 ns |
| 顺序遍历 | 对 `&[Node]` 简单下标循环；迭代器在 release 下展开同构 | ≥ 150 M 节点/s |
| 子树跳过 | `i + subtree_size` 一次读 + 加法 O(1) | ≤ 10 / 5 ns |
| 标量取值 | `nodes[i]` 索引 + tag 匹配 + 位域提取，无 `Result` | ≤ 2 / 1 ns |
| 小数组随机访问 | 沿 `subtree_size` 跳 i 次 | ≤ 15 / 8 ns（i ≤ 8） |
| 可变文档构造 | Vec 追加 + 栈上父栈 + 容量复用；常见追加至末尾摊还 O(1) | ≥ 10 / 15 M 对象/s |
| 追加式构造 | 追加式写节点；复用模式零分配；无逐键临时分配 | 新建 ≥ 10/15 M；复用 ≥ 15/25 M 对象/s |

### 8.2 实测状态与基准补齐

PRD 6.3 已记录的可达项（编码、8 成员键查找、顺序遍历达标或超目标；解码节点吞吐、构造吞吐达达标线）与本设计一致。尚无专项实测的 4 项（大对象索引查找、子树跳过、标量取值、小数组随机访问）在本设计落地后补基准；设计中的结构选择（`subtree_size` 内联、`Node` 16B 紧凑）正是为这些指标服务。**标量取值目标 ≤ 1 ns 偏激进**（3–4 个周期内需完成索引 + 判别），沿用 PRD 目标但在基准中如实记录。

**分配约束**：访问热路径零分配（不构造临时 `Vec`/`String`/`Error` 的堆数据）；解码 ≤ 4 次；编码的字典采样至多 48 个键的哈希（可栈上完成，不分配）；基准脚本自带分配计数验证。

## 9. 测试与基准计划

（与 PRD D3–D5、AC-01～AC-11 对齐）

- **单元测试**：每个模块内部的边界与算法测试（varint 极值/最短性、位域打包、路径解析、数值解析溢出与边界、哈希一致性）。
- **属性/往返测试**：随机生成文档（各类型、深浅嵌套、宽对象、空容器、标量根、转义/非 UTF-8 键、非法 UTF-8 文本）→ encode → decode → 与原文等价；再编码字节完全一致（确定性）。equivalence 按 PRD 比较规则（含顺序无关/顺序相关）。
- **畸形输入/模糊测试**：对合法编码做截断、位翻转、长度篡改、错误版本/标志、重复键、超深嵌套、越界偏移、非最短 varint、尾随数据；断言返回 `Err`、不 panic、无越界（可用 `cargo fuzz` 或自带变异器固定种子）。
- **编辑/构造器测试**：每个编辑操作前后不变量（validate 全通过）、顺序、子树整体移除、失败不改变状态；`DocBuilder` 与 `DocMut` 构造同构文档结果一致（AC-06）；借出式写入的偏移正确性与 `source` 越界拒绝。
- **性能基准**：固定语料（典型配置、大文档、宽对象、深层嵌套、数值密集、字符串密集）；`--release`、`lto="thin"`、`codegen-units=1`、单线程；多次取中位数结果写 `bench/results/latest.json`；对 4 个待补项先建基准再实现优化。
- **分配测试**：访问热路径零分配、解码 ≤ 4 次分配、复用构造零新分配（可用计数分配器在测试构建中验证）。
- **feature 矩阵**：`cargo test`、`cargo test --features serde`、`cargo test --no-default-features`。
- **校验与安全**：`validate`/`validate_strict` 对人为破坏的内部状态能检出；大端目标编译失败（可用交叉编译检查）。
- **已决语义回归测试**（锁住第 12 章决策）：`Dec` 精确比较（`-0.0 == +0.0`、NaN == NaN、纳秒级差异不等）；FhBin 对 `-0.0`/`NaN`/`±Inf` 位型逐位往返；数字解析对 `1e999`/`1e-400` 返回 `NumberOutOfRange`；文本化非有限值 → `null`；`to_mut()` 对非法 UTF-8 文本/键返回 `InvalidUtf8`、`to_mut_shallow()` 容器置空；`DocBuilder` 重复键由 `validate_strict()` 检出；字典启用与内联两种编码形态均可解码；尾随/声明外多余字节被拒绝。

## 10. 里程碑与模块对应

| 阶段 | 主要模块 | 完成标志 |
|---|---|---|
| M0 数据模型与扁平布局 | `node.rs`、`doc.rs` 导航、`validate.rs` 骨架 | 结构不变量与基础访问成立 |
| M1 FhBin 编解码 | `fhbin/*`、`decode/encode` | 往返、确定性与畸形输入测试通过 |
| M2 访问、查询与对象索引 | `doc.rs`、`path.rs`、`index.rs`、`num.rs` | 访问语义与性能达标 |
| M3 编辑与构造器 | `doc_mut.rs`、`builder.rs` | 编辑语义、freeze、复用与吞吐达标 |
| M4 数值、比较、可选 serde | `num.rs`、`doc.rs` 比较、`serde/` | 功能验收通过 |
| M5 性能调优与基准门禁 | `benches/`、`fhbin` 优化、分层阈值复核 | 第 6 章指标达成或偏差受控 |

## 11. 风险与应对（实现视角）

| 风险 | 设计应对 |
|---|---|
| 扁平前序插入/删除平移 O(n) | 追加/末尾常见路径摊还 O(1)；批量编辑建议重建；文档明确复杂度 |
| `Doc` 无内部可变缓存与惰性 UTF-8 校验的取舍 | 仅在可变对象上缓存校验位；`Doc` 每次校验或由调用方先做 `validate_strict` |
| 解码输出小于输入（压缩）导致偏移回绕/截断 | 所有长度/偏移加法 checked，输入边界严格校验 |
| 借用源缓冲的生命周期难度 | 偏移模型 + `'src` 绑定；`decode_owned` 拥有输入；API 明确标注生命周期 |
| 大对象重复键检查 O(m²) | 成员数 ≤ 32 线性；> 32 用 FNV-1a 哈希 + 排序确认，复用 scratch（同 EiData） |
| 浮点容差破坏等价关系 | 已决：`Dec` 精确比较（`-0.0 == +0.0`、NaN 视为相等），不做容差；仅实现 `PartialEq` |

## 12. 已决问题（沿用 EiData 同项目决策）

> 以下 7 项为原设计草案的开放问题，**决策与 EiData 项目（`/Users/solidest/WorkBuddy/spaces/2026_12_02_09-45-28`）的既定结论一致**；相关设计已同步到上文对应章节。

1. **`Dec` 相等语义 vs 哈希一致性** → **采用精确比较**：`a == b || (a.is_nan() && b.is_nan())`（IEEE `==` 下 `-0.0 == +0.0`；NaN 视为相等）。原相对误差/容差方案废除（不满足传递性，无法与哈希一致）；不提供 `eq_approx`。`Doc`/`NodeView` 只实现 `PartialEq`、不实现 `Eq`（EiData 代码审查 P3-6 的结论）。可选 `Hash` 与精确语义一致（先规范化 `-0.0`/NaN 再哈希）。PRD FR-04.2 措辞需同步改为精确比较。
2. **非有限浮点输出约定** → **数字解析拒绝非有限结果**（`1e999` → `NumberOutOfRange`；`1e-400` 下溢丢精度同样拒绝）；值模型与 FhBin **原样保留 IEEE 位型**（不规范化 NaN）；**文本化输出将 `NaN`/`±Inf` 映射为 `null`**（EiData BR-20）；`-0.0` 保留符号位。
3. **`to_mut()` 的"浅拷贝"语义** → `to_mut()` 为**显式深拷贝**，文本或键非法 UTF-8 时返回 `Err(InvalidUtf8)`（不做 lossy 替换）；`to_mut_shallow()` 复制标量、容器复制为**空容器**（EiData 对应 C 的 `Duplicate(recurse=false)`）；两者返回 `Result`。删除原草稿的 `into_mut` 解释；复用走 `DocMut::into_builder()` / 缓冲归还。
4. **键字典与宽对象索引的启用阈值** → 键字典：`node_count < 128` 内联；否则采样前 **48 个成员键**用 FNV-1a 判重，有重复启用字典，全互异退回内联；字典按首次出现顺序、位于节点流之后、单遍编码。对象查找：**≤ 8 成员线性**，> 8 成员显式建 FNV-1a 开放寻址索引（`build_indexes(min_members)` 批量入口）；重复键查重/解码唯一性：**≤ 32 线性、> 32 哈希排序**（O(m log m)）。均为 EiData 已实测参数；M5 仅做复核，不改变默认规则。
5. **附加数据段当前版本的合法形态** → 沿用 EiData 可选段演进规则（flags 标记 + 长度前缀，按长度跳过）：`EXTRA` 置位时按 `extra_len` 校验边界并整段跳过（内容不透明、不解释）；**规范编码器永不产生非空附加段**（`EXTRA`/`extra_len` 恒为 0）；未知 flag 位必须为 0 并拒绝。
6. **是否增加极短字符串/小整数内联变体** → **不增加**。保持 `tag + payload` 简单规范：布尔已由 tag 内联、小整数由 zigzag varint 自然压缩为 1–2 字节；不为极短字符串引入额外内联编码（EiData 同样采用 varint 负载，未设内联变体）。若未来确需变更，递增 `version`，不在同版本扩展 tag。
7. **解码输入是否允许尾部多余数据** → **不允许**：`total_len == input.len()`，节点流/字典/附加段必须精确耗尽声明长度，声明之外的任何字节都报错（EiData 解码 `total_len == buf.len()` 且要求 "无未解释尾字节"）。拼接/流式场景由调用方按头部 `total_len` 自行切分后再传入。

---

*文档结束。实现与本文设计不一致时，以 PRD 需求为准并同步修订本文档。*
