# fh_data 技术设计文档

| 项 | 内容 |
|---|---|
| 文档名称 | fh_data 技术设计文档 |
| 版本 | v1.5 |
| 日期 | 2026-12-18 |
| 状态 | 核心、外部格式支持 API、统一 `tracing` 基线与 0.4.0 重构底座已实现（见 §5.1～§5.3 与 ADR 0003/0004） |
| 需求基线 | `docs/PRD.md` v2.5 |
| 关联文档 | `README.md`、`docs/FHBIN_SPEC.md`（FhBin 格式规范，本文章节 4 为设计说明）、`docs/UPGRADE.md`（JSON / TOML / MessagePack 格式支持升级方案）、`docs/CANONICAL.md`（规范化内容形式）、`docs/REFACTOR_REPORT.md`（0.4.0 验收报告）、`docs/adr/0003-tracing-baseline.md`、`docs/adr/0004-refactor-0.4.md` |

> 本文档回答"**如何实现** PRD 定义的需求"：数据结构、内存布局、格式布局、API 形态与关键算法。PRD 定义"**做什么**"，两者冲突时以 PRD 为准并修订本文档。FhBin 字节布局的**规范文本**以独立格式规范为唯一事实源，本文第 4 章描述其设计意图与校验流程。

---

## 1. 设计原则

1. **读写同构**：`Doc`（只读）、`DocMut`（可编辑）、`DocBuilder`（构造）共享同一套扁平节点表示，使 `freeze`、零拷贝编码、复用缓冲都退化为"移动向量"而非数据重排。
2. **热路径零抽象**：访问、查找、迭代、跳转只做数组下标与整数位运算，不经过迭代器适配层、不分配、不返回 `Result`。
3. **偏移而非指针**：文档内所有字符串/字节/键引用都是相对缓冲区的 `(off, len)` 偏移，不持有裸指针或引用。这使"文档拥有缓冲"与"文档借用缓冲"可以共用同一套节点表示，也避免自引用结构。
4. **正确性由构造保证，校验显式执行**：正常路径由不变量维护前置条件；解码与公开校验接口负责拒绝非法输入；恶意输入在任何路径都不 panic。
5. **性能以基准为准**：所有标注"热路径"的设计都对应第 8 章的指标；阈值类参数（键字典采样规则、对象索引/查重分档）为本文档既定设计决策（见第 12 章），后续由基准复核，不随意改动。

## 2. 总体架构

单 crate，默认构建启用 `formats`（`json` / `toml` / `msgpack`；0.4.0 起与 `serde` 解耦，`toml` 仅依赖 `toml_edit` 最小解析特性，`json`/`msgpack`/`schema` 无第三方依赖）；`tracing` 与 `getrandom` 为必需基础依赖（不通过 feature 关闭）。可通过 `default-features = false`（或关闭默认 feature）排除格式/serde/schema 可选依赖，此时仅保留 `tracing`/`getrandom` 基础依赖。

```text
src/
  lib.rs          公开根：重导出类型与函数
  error.rs        Error / ErrorCode / Result
  node.rs         Node 布局、ValueTag、flags、打包/解包辅助
  doc.rs          Doc<'a>、Store、导航与读取（NodeView/DocView）、子树编码/比较
  doc_mut.rs      DocMut、编辑操作、freeze/to_mut
  builder.rs      DocBuilder、缓冲复用、借出式写入
  index.rs        ObjectIndex（对象级哈希索引）
  path.rs         路径解析（点/方括号路径、RFC 6901 风格指针）
  num.rs          标量级整数/浮点文本解析与格式化（辅助接口）
  validate.rs     普通校验与严格校验
  fhbin/
    mod.rs        decode / decode_owned / encode 入口
    varint.rs     规范变长整数（编码、解码、最小性校验）
    encode.rs     FhBin 编码器
    decode.rs     FhBin 解码器
  serde_impl.rs   feature = "serde"：Serialize / Deserialize 适配
  trace.rs        统一 tracing 基线：Span/字段/错误事件、共享 TraceContext/25B 编码/hex/随机 helper
  source.rs       SourceMap/SourceSpan/LineCol 与解析器稀疏 span 构建器（§5.3）
  diagnostic.rs   零分配 Diagnostic/ErrorDetail、PathStack、Doc::path_of/diagnose_error
  diag_path.rs    内部 owned JSON Pointer 构建辅助
  merge.rs        多文档合并、Origin/OriginMap、冲突与可插拔策略
  diff.rs         确定性语义 diff、校验式 Patch/PatchOp 应用
  canonical.rs    规范化内容编码与流式稳定摘要（SHA-256，§5.3）
  schema.rs       feature = "schema"：轻量 Schema 描述符、批量校验、默认值、JSON Schema 映射
  stream.rs       零分配 DocCursor/DocVisitor、DocMemory 与 DecodeLimits 映射
  format/         外部格式支持适配（JSON / TOML / MessagePack，feature 门控；见 §5.1）
    mod.rs        公共值映射/错误辅助
    json.rs       feature = "json"：JSON 编解码适配
    toml.rs       feature = "toml"：TOML 编解码适配
    msgpack.rs    feature = "msgpack"：MessagePack 编解码适配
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

- 节点下标类型：`pub type NodeId = u32;`（`nodes` 数组下标，根为 0；与 `NodeView.id: u32` 对应）。
- 内存 `ValueTag` 共 8 类，布尔只占一类（`data` 为 0/1）；FhBin 线格式将布尔拆为两个 tag（`0x01` = false、`0x02` = true，见 4.3），解码时二者都映射为内存 `Bool` 节点，编码时按 `data` 写对应线格式 tag；其余 7 类一一对应。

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
    store: Store<'a>,
}

pub(crate) struct Store<'a> {
    nodes: Vec<Node>,
    keys: Vec<KeyRef>,
    owned: Vec<u8>,            // 自有主字节缓冲（owned 解码/owned builder/DocMut）
    borrowed: &'a [u8],        // 借用的主字节缓冲（零拷贝解码/借出式 builder）
    aux: Vec<u8>,              // 借出式 builder 中复制数据的内部独立缓冲
}
```

- **偏移自洽**：节点里只保存相对主/辅缓冲的 `u32` 偏移，不保存指针，因此若存在自有缓冲或借用缓冲都不产生自引用问题——`decode_owned(Vec<u8>)` 把输入 `Vec` 直接移入 `store.owned`，`decode(&'a [u8])` 把输入切片存入 `store.borrowed` 且 `owned` 为空；`owned.is_empty()` 选择借用主缓冲，否则选择自有主缓冲。节点偏移照旧有效，实现"接收自有缓冲的解码"无复制。
- **零拷贝**：`decode(&'a [u8])` 后所有 Text/Bin/键偏移都指向输入缓冲中的对应字节位置；`borrowed` 绑定输入生命周期 `'a`。
- `Doc` 不实现 `Clone`；`to_owned()` 把字节整体复制为自有 `Doc<'static>`；跨线程共享用 `Arc<Doc>`。
- `Doc` 自动满足 `Send + Sync`（仅含 `Vec`/`&[u8]`），不含 `Cell`/`Rc` 等内部可变状态。
- 内部还保留按值传递的 `View<'d>`（`nodes/keys/primary/aux` 四个切片），供路径、校验、比较、编码等泛型函数使用；`Doc` 与 `DocMut::as_doc()` 共享同一份实现。

**`NodeView<'d>`**：轻量 `Copy` 视图（16 B），内部为 `&'d Store<'d>` + `u32` 节点下标 + 缓存的直接子节点数（`u32`，未缓存时可由节点惰性加载）。所有读取方法都绑定文档生命周期：

```rust
#[derive(Clone, Copy)]
pub struct NodeView<'d> {
    store: &'d Store<'d>,
    id: u32,
    children: u32, // 缓存的直接子节点数；0 表示标量或空容器，未知时为哨兵
}
```

- `DocView<'d>` 同样只保存 `&'d Store<'d>`（8 B），`Children`/`Entries`/`DocIter` 保存同一轻量引用；`NodeView` 由 72 B 缩为 16 B，递归遍历/子节点迭代不再复制 4 个切片。
- 遍历步进对容器子节点做分支：标量子节点步长为 1，容器读取 `subtree_size`，避免标量数组迭代出现"加载→条件→下一地址"的依赖链停顿。

读方法：`is_null() / as_bool() -> Option<bool> / as_i64() -> Option<i64> / as_f64() -> Option<f64> / as_str() -> Result<&str, Error> / as_bytes() -> Option<&[u8]> / as_str_raw_bytes() -> Option<&[u8]> / as_array() -> Option<...> / as_object() -> Option<...> / len() / get_key(&self, key: &[u8]) -> Option<NodeView> / get_index(&self, i: usize) -> Option<NodeView> / iter() / entries() / get_path(...) / pointer(...) / subtree_end() ...`。

- `as_str()` 是唯一允许返回 `&str` 的入口：类型不是 `Text` 返回 `InvalidTag`；未校验时先做 UTF-8 校验，失败返回 `InvalidUtf8`，不通过的话不泄出 `&str`；原始字节始终可由 `as_str_raw_bytes()` 访问（不做 UTF-8 校验，类型不是 `Text` 返回 `None`）。
- `as_bytes()` 仅对 `Bin` 返回 `Some`，其余类型返回 `None`；类型不符的取值接口统一返回 `None`（`as_str()` 因 UTF-8 校验可能失败而返回 `Result`）。
- 越界/类型不符的访问返回 `None` 或约定默认值（`get_i64()` 返回 0 等便捷接口），不 panic。
- 遍历接口 `entries()` 产出 `(&[u8] key, NodeView)`，键保留原始字节，不要求 UTF-8。

### 3.4.1 可选解码资源限制 `DecodeLimits`

```rust
pub struct DecodeLimits {
    pub max_nodes: usize,
    pub max_keys: usize,
    pub max_alloc_bytes: usize, // nodes + keys + 宽对象校验 scratch 峰值逻辑容量
}
impl DecodeLimits { pub const fn unlimited() -> Self; }
pub fn decode_with_limits(input: &[u8], limits: DecodeLimits) -> Result<Doc<'_>>;
pub fn decode_owned_with_limits(input: Vec<u8>, limits: DecodeLimits) -> Result<Doc<'static>>;
```

默认 `decode`/`decode_owned` 等价于 `unlimited()`，走零限制快速路径；有限制时在 push、表增长与宽对象 scratch 分配前检查预算，超限返回 `LimitExceeded`。语义详见 [ADR 0002](adr/0002-decode-limits.md)。

### 3.5 可变文档 `DocMut`

```rust
pub struct DocMut {
    store: Store<'static>,     // nodes/keys/owned(buf) 全部自有；borrowed 为空、aux 为空
    root_key_bloom: u64,       // 根对象成员键 64 位 bloom（无假阴性）
    wide_cache: Option<Box<WideCache>>, // >32 成员对象的惰性键索引
    _not_sync: PhantomData<Cell<()>>,
}
```

- 复用与 `Doc` 完全相同的 `Node`/`KeyRef` 布局与 `Store` 容器，只是字节存储固定为 `store.owned`（`DATA_AUX`/`KEY_AUX` 恒为 0）。
- `DocMut: Send`（不实现 `Sync`）；拥有数据，不借用任何外部缓冲。
- `freeze(self) -> Doc<'static>`：直接把 `Store` 的 `nodes`/`keys`/`owned` 移入 `Doc` 的 `Store`，**无复制、无重排、无重新编码**；产出满足全部不变量。
- 写入时把新字节追加到 `store.owned` 尾部；被删除/替换的旧字节暂留在缓冲中（占位垃圾），由显式 `DocMut::compact()`/`shrink_to_fit()` 在非热路径清理：按存活字节精确重建 `owned`、移除未引用键表项并重映射 `node.key`、收缩内部容量（设计约定：`take`/替换立即搬移节点，不留下不可达节点）。
- 只读访问通过 `DocMut::as_doc(&self) -> DocView<'_>` 提供一个轻量借用视图：`DocView<'d>`/`NodeView<'d>` 借用 `&'d Store<'d>`（`Store<'static>` 协变缩短），对外暴露与 `Doc` 相同的只读方法（节点视图 `NodeView<'d>`、路径、索引等），与 `Doc` 共用同一套导航/比较/路径实现。
- **构造/编辑快路径**：根对象插入标量、字节串或空数组且根键 bloom 判定不存在时，走专用追加路径（直接追加键/字节/节点并更新根计数与 bloom，跳过通用子树验证/递归写入/线性扫描）；其余对象与小对象仍走通用路径。bloom 位只增不减（删除只产生假阳性），无假阴性，碰撞时退回通用查重。`insert_text`/`insert_bytes`/`insert_int`/`insert_dec`/`insert_bool` 直接接受借用标量/文本/字节并走同一准备节点路径（`insert_prepared`），无需构造临时 `Value` 或 `String`；既有键 upsert、嵌套对象、类型错误与原子性语义与 `insert` 一致。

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
    stack: [NodeId; 128],      // 栈上固定深度栈，只存打开容器节点下标，不分配
    top: u8,
    pending_key: Option<PendingKey>,
}
```

- 构造流程只追加：`begin_object()/end_object()`、`begin_array()/end_array()`、`key(&[u8])`、`null()/bool()/int()/dec()/str()/bytes()`。每写入一个节点即追加到 `nodes` 末尾，并把当前打开父容器节点低 32 位的 `child_count` 直接加一（打开期间 `subtree_size` 尚未回填）；`end_*` 时用 `nodes.len() - idx` 回填该容器的 `subtree_size`（容器节点在 `begin_*` 时占位写入，结束时原地修改）。
- 无逐节点临时容器、无逐键堆分配（`key()` 只记录待定键，写入下一个节点时登记 `KeyRef`）。栈为 `[NodeId; 128]` 的栈上数组（512 B，而不是每帧带多个字段的展开帧），查找父容器/对象类型直接读对应节点；构造器本身无嵌套堆分配。
- **非法状态**：`end_*` 与当前容器类型不符、未 `finish` 时仍有打开容器、`key()` 后未跟节点即结束/关闭、深度超限，均返回 `Error`，不 panic。
- **不做键唯一性检查**（保持构造热路径零查重开销）；重复键可用 `validate_strict()` 检出，文档须提示。
- **借出式写入**：调用方先绑定源缓冲（`DocBuilder::with_source(&'src [u8])` 或 `borrow(source)`），`str_borrowed(&'src [u8])` / `bytes_borrowed(&'src [u8])` 校验入参切片落在源缓冲范围内（起止指针相减得偏移），只登记 `(off, len)` 而不复制。`finish()` 时若绑定了源缓冲，产出 `primary = Borrowed(source)` 的 `Doc<'src>`；普通 owned 写入则产出 `primary = Owned(aux)`。若同时存在借出与 copied 数据，copied 数据放 `aux` 并由 `DATA_AUX`/`KEY_AUX` 选择（见 3.1）。
- **缓冲复用**：`DocBuilder` 暴露 `reset()`（清空保留容量）与 `recycle(doc)`（接收归还的 `Doc`/`DocMut` 向量与缓冲，清空复用）。`DocMut::into_builder()`、缓存的 builder 循环"构造 → 使用 → 复用"不重复分配（指标：复用模式 ≥ 15 M 对象/s）。

## 4. FhBin 格式设计（version 2）

> 规范性的字节定义以 FhBin 格式规范为准；本章给出设计约束、布局骨架与校验算法，足以指导实现。

### 4.1 设计目标

- **单遍解码**：解码器一次线性扫描即可建立节点表，无需两遍或随机跳转。
- **确定性输出**：同一文档编码字节唯一；变长整数只用最短形式；键字典决策由确定性采样规则决定；`Dec` 按 IEEE-754 位型原样编码（不规范化 NaN，`-0.0` 保留符号位）。
- **零拷贝**：Text/Bin/键的字节在输入中连续存放，节点只需记录相对输入的绝对偏移与长度。
- **健壮解码**：所有读取带边界检查；堆分配有界（设计预算：≤ 4 次，见 4.5）；深度用栈上定长栈校验。

### 4.2 总体布局

小端。所有多字节整数小端；"varint"为无符号 LEB128（每字节低 7 位数据 + 最高位续位，**必须最短**，超过 10 字节或非最短形式拒绝）。

```text
+---------------------------+
| Header (10 / 14 / 18 B)   |
+---------------------------+  offset = header_len
| Node stream               |  node_len 字节
+---------------------------+
| Key dictionary            |  dict_len 字节（仅 KEY_DICT 标志时存在，必须 > 0）
+---------------------------+
| Extra segment             |  extra_len 字节（仅 EXTRA 标志时存在，必须 > 0）
+---------------------------+
```

v2 头部布局（规范编码头部为 10 或 14 字节）：

| 偏移 | 大小 | 字段 | 说明 |
|---:|---:|---|---|
| 0 | 4 | `magic` | ASCII `"FHB2"` |
| 4 | 1 | `version` | 当前为 `2`；其它值（含已移除的 v1）报 `UnsupportedVersion` |
| 5 | 1 | `flags` | bit0 `KEY_DICT`；bit1 `EXTRA`；其余位必须为 0（否则拒绝） |
| 6 | 4 | `node_len` | 节点流字节数，u32 LE |
| 10 | 4 | `dict_len` | 仅当 `KEY_DICT` 置位时存在，必须 > 0 |
| 10 或 14 | 4 | `extra_len` | 仅当 `EXTRA` 置位时存在，必须 > 0 |

不变量（解码必校验）：`header_len = 10 + (dict_flag ? 4 : 0) + (extra_flag ? 4 : 0)`；`header_len + node_len + dict_len + extra_len` 不超过 `u32::MAX` 且必须等于 `input.len()`（大于输入为截断 `Truncated`，小于输入为尾随数据 `InvalidStructure`）；对应 flag 置位时该长度字段必须 > 0；**尾数据不存在**。规范编码器永不输出 EXTRA 段。

### 4.3 节点流语法

节点流从前序根节点开始，按前序语法展开。v2 使用单字节短 tag 降低小容器/短字符串/小整数开销，同时保持同一逻辑值只有一种规范表示：

```text
tag 0x00      := Null
tag 0x01/0x02 := Bool(false) / Bool(true)
tag 0x03      := Int    payload = zigzag_varint(i64)  -- 仅用于 -32..=127 之外
tag 0x04      := Dec    payload = u64 LE（IEEE-754 位型原样）
tag 0x05/0x06 := Text/Bin  payload = varint(len) suffix(len) -- 仅 len > 15
tag 0x07/0x08 := Array/Object payload = varint(child_count) node* -- 仅 child_count > 15
tag 0x09..=0x18 := 短 Text，len = tag - 0x09（0..15），payload = suffix(len)
tag 0x19..=0x28 := 短 Bin，len = tag - 0x19（0..15），payload = suffix(len)
tag 0x29..=0x38 := 短 Array，child_count = tag - 0x29（0..15），child node*
tag 0x39..=0x48 := 短 Object，child_count = tag - 0x39（0..15），member*
tag 0x49..=0xE8 := FixInt，value = tag - 0x49 - 32（-32..=127），无负载
tag 0xE9..=0xFF := 保留非法
member    := keyref node
keyref    := (无 KEY_DICT) varint(len) suffix(len)
           | (有 KEY_DICT) varint(dict_index)
```

- **规范化**：`-32..=127` 整数必须用 FixInt，否则 `0x03+zigzag varint`（`0x03` 编码 fixint 值返回 `InvalidStructure`）；`len≤15` 的 Text/Bin 必须用短 tag，`child_count≤15` 的容器必须用短 tag，反之为非规范形式（`InvalidStructure`）。保留区 tag 返回 `InvalidTag`。
- 每个节点恰好产生一个 16B `Node`；`suffix(len)` 为原始字节，解码偏移直接指向输入缓冲（零拷贝）。
- **浮点**：按 `to_bits()` 写 8 字节小端，位型原样保留（`-0.0`/NaN payload/`±Inf` 逐位往返）。
- 长度/计数受节点流剩余字节约束；深度上限 128 不变。

### 4.4 键字典与附加段

- **键字典**（按需启用，布局与决策同 v1）：
  - 启用时字典段为 `varint(entry_count) (varint(len) suffix(len))*`，`dict_index` 按首次出现顺序分配（确定性）；位于节点流之后，偏移 `header_len + node_len`。
  - **采样判定**：`node_count < 128` 直接内联；否则采样前 48 个成员键 FNV-1a 哈希，出现重复则启用字典，全互异退回内联。采样仅比较哈希，允许假阳性；解码器同时支持内联与字典两种形态。
  - 编码边写节点流边分配/追加字典条目，结束后拼到节点流尾部并回填头部。
- **附加段**：可选不透明字节区，解码按 `extra_len` 校验边界后跳过；规范编码器永不输出（`EXTRA=0`），未知 flags 位拒绝。

### 4.5 解码流程与校验

解码是单遍迭代扫描，不递归（深 128 用定长栈，避免恶意输入导致递归栈溢出）：

1. **头部校验**：长度 ≥ 10；`magic == "FHB2"`；`version == 2`；`flags` 无未知位；按 flags 读取 `dict_len`/`extra_len`（置位时必须存在且 > 0）；`header_len + node_len + dict_len + extra_len <= u32::MAX` 且恰好等于 `input.len()`；大于输入报 `Truncated`，小于输入（尾随数据）报 `InvalidStructure`。
2. **字典解析**（若 `KEY_DICT`）：字典段偏移 `header_len + node_len` 由头部给出；读 `entry_count`，逐条读 `len + bytes`，登记为输入缓冲中的偏移区间 `Vec<KeyRef>`；校验条目数、长度不越出字典段。
3. **节点流扫描**：维护固定栈 `StackFrame { node_idx: u32, remaining: u32, is_object: bool }`（栈深 ≤ 128，满栈再开容器即 `DepthLimit`）。每读一个节点：
   - 在 `nodes` 末尾追加 `Node`；
   - 若父为 Object，先读 `keyref`：无字典时 `len + bytes` 的绝对偏移成为该节点的 `KeyRef`（键字节在输入流内）；有字典时 `dict_index` 取已解析 `KeyRef`；越界索引报错；
   - 读 tag 与负载：按 v2 tag 表解析短/长形式；校验长度/计数边界、最短 varint 与 **规范 tag 形式**（非规范长形式/short 形式返回 `InvalidStructure`）；容器计数不得超过剩余节点流字节数；
   - Array/Object 弹入新栈帧；标量则消费父帧计数；数组连续标量使用内联快循环；
   - 帧 `remaining == 0` 时弹栈，循环直至根栈帧完成。
4. **唯一性与规范化检查**：
   - **键唯一性**：每个 Object 的成员键在容器内必须唯一。分档规则：成员数 ≤ 8 在解析时用长度掩码 + 命中后线性字节比较增量判重；> 8 在解析结束后用可复用开放寻址 `KeySet` 校验（槽位 64 位打包 `hash32 | node_id`，哈希命中后字节精确比较，O(m) 期望时间，不排序、不出现 O(m²)）；严格校验对 2..=32 成员用栈上两两比较、>32 复用同一 `KeySet`。重复则 `DuplicateKey`。
   - varint 必须最短形式（拒绝过长编码，保证同一逻辑值只有一种字节表示）。
   - 节点流结束位置必须恰为 `header_len + node_len`，栈必须正好清空（单根、无孤儿、无截断）。
   - **小根对象快路径**：根为 Object、内联键、无字典/附加段时：`node_len ≤64` 先用极紧凑栈数组（≤8 标量成员，约 200 B 栈帧）解析，命中嵌套容器/超限/错误则安全回退；`node_len ≤128` 使用带小帧栈的栈上解析器（≤32 节点、深度 ≤16）完整支持嵌套容器，仅在成功时构造精确大小 `Vec`，否则回退通用解码器以保持错误码/位置一致。`small` 语料解码分配为 2 次 / 328 B。
   - **容量预估**：解析前 peek 根容器子节点数，并校验 `child_count ≤ 剩余节点流字节数`（畸形输入不会用不可能的子节点数触发超量预分配）；节点表初始容量取 `max(基础估算, 根下界)` 并限制在 8M 条目内，超过后按已观测的字节/条目比在冷路径 `reserve_exact` 一次；键表在首次内联键或字典解析时按根对象成员数/字典条目数精确预留。大文档（如 64 MB 语料）解码分配次数 ≤3。
   - **宽根对象校验快捷路径**：`decode` 对无字典宽内联根对象在线索化：若整个键表恰好只含根对象的成员键（`keys.len() == root_child_count`），直接对键表做哈希判重（无节点遍历/键索引间接寻址）；否则按根对象节点校验或通用宽对象扫描校验。哈希为确定性 32 位混合哈希，哈希命中仍逐字节精确比较，保证正确性。
5. **构造 `Doc`**：`nodes`、`keys` 移入 `Store`；借用解码把输入切片放入 `store.borrowed`（`owned` 为空），完成。

分配预算（设计约定：≤ 4 次）：`nodes` 一次（增长时冷路径最多一次）、`keys` 至多一次、字典 `Vec` 至多一次、宽对象唯一性 `KeySet` 槽位至多一次（同一文档多个宽对象共享复用同一槽位缓冲）；小根对象快路径为 2 次（nodes+keys）或 1 次（空对象）。对 ≤4 KiB 的小节点流按「每键成员至少 2 字节」上界估算键表容量（键表初值取 `node_len/2+8`，节点表取 `node_len/8+8` 且与根下界取大），保证嵌套宽对象等对象密集小文档的 nodes/keys 不重复增长、总分配 ≤4 次；更大节点流仍按根节点 peeking 与观测字节/条目比增长。不分配任何字符串副本。畸形输入的可放大分配上界：初始预分配受输入节点流长度与 8M 节点上限共同约束（不可能的子节点数在 peek 阶段即忽略并交由主循环报错），增长仅按已观测字节/条目比在冷路径发生；`tests/alloc_count.rs` 对小输入声明巨大根子节点数的数组/对象验证分配 ≤4 KiB，并验证嵌套宽对象 ≤4 次分配。已提供可选 `DecodeLimits { max_nodes, max_keys, max_alloc_bytes }` 与 `decode_with_limits` / `decode_owned_with_limits`（见 [ADR 0002](adr/0002-decode-limits.md)）：默认不限制且不影响无限制热路径；有限制路径在 push/增长/宽对象校验 scratch 前检查预算并返回 `LimitExceeded`。`tests/limits.rs` 覆盖边界与畸形输入。

`decode_owned(Vec<u8>)`：同上流程，结束后将输入 `Vec` 移入 `store.owned`（`borrowed` 为空），偏移不变（偏移而非指针，见 3.4）。

### 4.6 编码流程

1. 文档由构造/解码保证不变量（可选调试校验）；检查总输出大小 ≤ `u32::MAX`。
2. **采样判定字典**：按 4.4 规则采样前 48 个成员键（FNV-1a 哈希判重），且 `node_count < 128` 时直接内联；不做全量预扫描。
3. 写入 10/14 字节 v2 头部占位（按是否启用字典决定），写节点流：前序遍历 `nodes`，按规范短/长 tag 表写记录（FixInt/短 Text/Bin/短 Array/Object 优先，长形式仅用于范围外）；Text 先通过 UTF-8 校验（`TEXT_VALIDATED` 可用时跳过），失败返回 `InvalidUtf8`。成员节点前写键引用：字典模式首次出现键分配 `dict_index` 并追加 `(len, bytes)` 到独立 dict 缓冲，成员写 `varint(dict_index)`；否则内联 `varint(len)+bytes`。
4. 将 dict 缓冲追加到节点流之后（`dict_len` 区段），回填头部 `node_len`/`dict_len`（不写 `total_len`/`reserved`）；输出缓冲可复用：`encode_fhbin_into(&mut Vec<u8>)` 清空保留容量。
5. 编码结果确定：无随机、无 hash 顺序影响（键字典顺序为首次出现顺序，非哈希序）。

子节点子树编码（FR-02.4）：对 `NodeView` 执行同样的编码但以该节点为根、重新生成独立 FhBin 文档；其偏移仍指向同一底层缓冲，因此无需先克隆子树。

### 4.7 零拷贝与所有权对应关系

| 场景 | `Store.owned` | `Store.borrowed` | `Store.aux` | 拷贝内容 |
|---|---|---|---|---|
| `decode(&'a [u8])` | 空 | `input` | 空 | 仅节点表/键表（结构数组） |
| `decode_owned(Vec<u8>)` | 输入 `Vec` | 空 | 空 | 仅节点表/键表 |
| `DocBuilder::with_source(src)` + 全借出写入 | 空 | `src` | 空（或仅复制项） | 节点表/键表；复制项进 `aux` |
| `DocBuilder` 普通写入 / `DocMut` | 字节缓冲 | 空 | 空 | 节点表/键表；字节追加自有缓冲 |
| `Doc::to_owned()` | 复制主字节 | 空 | 复制 | 整体复制 |

## 5. 公开 API 设计要点

```rust
// 节点下标
pub type NodeId = u32;   // nodes 数组下标，根为 0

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
    pub fn shrink_to_fit(&mut self);
    pub fn to_mut(&self) -> Result<DocMut, Error>;           // 深拷贝；非法 UTF-8 文本/键返回 InvalidUtf8
    pub fn to_mut_shallow(&self) -> Result<DocMut, Error>;   // 浅拷贝：标量复制，容器复制为空容器
    pub fn build_indexes(&self, min_members: usize) -> ObjectIndexes<'_>;
    pub fn into_builder(self) -> DocBuilder<'static>;        // 归还缓冲（owned 文档）
}

// 可变文档
impl DocMut {
    pub fn null() / bool(b) / int(i) / dec(f) / empty_array() / empty_object();
    pub fn int_array(values: &[i64]) -> Result<DocMut, Error>;
    pub fn dec_array(values: &[f64]) -> Result<DocMut, Error>;
    pub fn f32_array(values: &[f32]) -> Result<DocMut, Error>;
    pub fn bool_array(values: &[bool]) -> Result<DocMut, Error>;
    pub fn push(&mut self, parent: NodeId, value: Value) -> Result<NodeId, Error>;
    pub fn insert_at(&mut self, parent: NodeId, pos: usize, value: Value) -> Result<(), Error>;
    pub fn insert(&mut self, object: NodeId, key: &[u8], value: Value) -> Result<(), Error>;       // upsert
    pub fn insert_new(&mut self, object: NodeId, key: &[u8], value: Value) -> Result<(), Error>;   // 冲突报错不改容器
    pub fn insert_text(&mut self, object: NodeId, key: &[u8], value: &str) -> Result<(), Error>;   // 借用写入，免 String 分配
    pub fn insert_bytes(&mut self, object: NodeId, key: &[u8], value: &[u8]) -> Result<(), Error>;
    pub fn insert_int(&mut self, object: NodeId, key: &[u8], value: i64) -> Result<(), Error>;
    pub fn insert_dec(&mut self, object: NodeId, key: &[u8], value: f64) -> Result<(), Error>;
    pub fn insert_bool(&mut self, object: NodeId, key: &[u8], value: bool) -> Result<(), Error>;
    pub fn set_text(&mut self, parent: NodeId, pos: usize, value: &str) -> Result<(), Error>;
    pub fn set_bytes(&mut self, parent: NodeId, pos: usize, value: &[u8]) -> Result<(), Error>;
    pub fn set_int(&mut self, parent: NodeId, pos: usize, value: i64) -> Result<(), Error>;
    pub fn set_dec(&mut self, parent: NodeId, pos: usize, value: f64) -> Result<(), Error>;
    pub fn set_bool(&mut self, parent: NodeId, pos: usize, value: bool) -> Result<(), Error>;
    pub fn set_path_text(&mut self, path: &str, value: &str) -> Result<(), Error>;
    pub fn set_path_bytes(&mut self, path: &str, value: &[u8]) -> Result<(), Error>;
    pub fn set_path_int(&mut self, path: &str, value: i64) -> Result<(), Error>;
    pub fn set_path_dec(&mut self, path: &str, value: f64) -> Result<(), Error>;
    pub fn set_path_bool(&mut self, path: &str, value: bool) -> Result<(), Error>;
    pub fn remove(&mut self, parent: NodeId, pos: usize) -> Result<(), Error>;
    pub fn remove_key(&mut self, object: NodeId, key: &[u8]) -> Result<(), Error>;
    pub fn take(&mut self, parent: NodeId, pos: usize) -> Result<Value, Error>;
    pub fn take_key(&mut self, object: NodeId, key: &[u8]) -> Result<Value, Error>;
    pub fn set_path(&mut self, path: &str, value: Value) -> Result<(), Error>;
    pub fn as_doc(&self) -> DocView<'_>;   // 只读借用视图（与 Doc 共用导航/读取实现）
    pub fn freeze(self) -> Doc<'static>;
    pub fn compact(&mut self);             // 压缩死字节与未引用键，重映射 node.key 并收缩容量
    pub fn shrink_to_fit(&mut self);       // 容量收缩（等价于 compact + 收缩）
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
    pub fn finish(&mut self) -> Result<Doc<'src>, Error>;   // 清空构建状态（缓冲随 Doc 移出），builder 可继续 reset/recycle 使用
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
- `Value` 为写入用的 owned 临时值枚举：`Null/Bool/Int/Dec/Text(String)/TextBytes(Vec<u8>)/Bytes(Vec<u8>)/Array(Vec<Value>)/Object(Vec<(Vec<u8>, Value)>)`；编辑接口接收 `impl Into<Value>`（提供常用标量/字符串/字节串的 `From` 转换，`Value` 本身亦可直接传入），避免调用方额外包装。
- `ObjectIndex` 由用户显式构建并借用 `&'d Doc`（生命周期绑定文档，PRD FR-02.5）；`Doc` 本身不可变且无内部可变缓存，不自动建表。构建 O(k)，查找 O(1)；哈希为 FNV-1a、固定种子（不依赖随机种子，满足 G5）。查找阈值：**≤ 8 成员线性；> 8 成员若已建索引走哈希，否则仍线性**；`build_indexes(min_members)` 为一次性为多个对象建索引的便捷入口。
- `Doc`/`NodeView` 只实现 `PartialEq`（不实现 `Eq`），比较语义见 6.7。
- **`to_mut` / `to_mut_shallow` 语义**：`to_mut()` 为显式深拷贝，复杂度 O(节点 + 字节)，文档与命名须体现成本；文本或键不是合法 UTF-8 时返回 `Err(InvalidUtf8)`，不做 `from_utf8_lossy` 静默替换（不可逆改写）。`to_mut_shallow()` 复制标量值，容器复制为**空容器**（不递归复制子节点，对应浅拷贝语义）。
- **`DocBuilder` 不做键唯一性检查**（降低构造热路径成本）；唯一性由 `validate_strict()` 检出，文档须提示。`DocMut` 的 `insert`/`insert_new` 仍维持容器内键唯一。
- serde（FR-08）：`Serialize` 直接遍历节点；`Deserialize` 用 `DocBuilder` 构造 owned 文档并在结束时校验对象键唯一性（重复键返回错误）（`visit_str`/`visit_borrowed_str`/`visit_bytes` 等统一复制进自有缓冲，生命周期实现为 `impl<'de, 'a> Deserialize<'de> for Doc<'a>`（输出 owned，兼容 `DeserializeOwned` 与 `Doc<'static>`））；对象保持输入顺序；字节串走 `visit_bytes`；在文本格式中的有损表示写入 README 说明。

### 5.1 外部格式支持 API（feature 门控，已实现）

> 本节为 PRD v2.3 FR-09 的设计说明，已于 0.2.0 实现；实施阶段、决策与验收见 `docs/UPGRADE.md`。

**Feature 设计**

| Feature | 依赖 | 能力 |
|---|---|---|
| 默认（`default = ["formats"]`） | `formats` | FhBin / 访问 / 编辑 / 构造 + 三类格式 API | 默认构建包含三类格式支持（不含 `serde`/`schema`） |
| `serde` | `dep:serde` | 通用 `Serialize` / `Deserialize`（既有） | 0.4.0 起需显式启用，不由格式 feature 传递启用 |
| `json` | 无 | JSON API + `*_with_source` | 自有严格解析/写出 |
| `toml` | `dep:toml_edit`（`parse`,`unbounded`） | TOML API + `*_with_source` | 无 `serde`/`toml` 传递依赖 |
| `msgpack` | 无 | MessagePack API | 自有严格解析/写出 |
| `formats` | `json` + `toml` + `msgpack` | 聚合 feature | 不隐含 `serde`/`schema` |
| `schema` | 无 | 轻量 Schema 批量校验（可选，默认关闭） | §5.3 |

默认构建必须包含 `json`、`toml`、`msgpack` 三类格式 API（经 `default = ["formats"]`）。格式能力隔离在格式模块内，核心 FhBin/访问/构造代码不因启用格式能力改变；通过 `default-features = false` 可关闭默认 feature 并按需启用，此时依赖树无第三方格式/serde 依赖（`tracing`/`getrandom` 基础依赖除外）且与核心实现一致。0.4.0 起 `formats` 不再传递启用 `serde`（`cargo tree --no-default-features --features formats` 仅含 `toml_edit` 解析闭包与必需基线依赖）。

**API 形态**

```rust
// feature = "json"
impl<'a> Doc<'a> {
    pub fn from_json(src: &'a str) -> Result<Doc<'a>, Error>;
    pub fn from_json_slice(src: &'a [u8]) -> Result<Doc<'a>, Error>;
    pub fn from_json_owned(src: String) -> Result<Doc<'static>, Error>;
}
impl Doc<'_> {
    pub fn to_json_string(&self) -> Result<String, Error>;
    pub fn to_json_vec(&self) -> Result<Vec<u8>, Error>;
    pub fn write_json(&self, out: &mut impl std::io::Write) -> Result<(), Error>;
}

// feature = "toml"
impl Doc<'static> {
    pub fn from_toml(src: &str) -> Result<Doc<'static>, Error>;
}
impl Doc<'_> {
    pub fn to_toml_string(&self) -> Result<String, Error>;
}

// feature = "msgpack"
impl<'a> Doc<'a> {
    pub fn from_msgpack(buf: &'a [u8]) -> Result<Doc<'a>, Error>;
    pub fn from_msgpack_owned(buf: Vec<u8>) -> Result<Doc<'static>, Error>;
}
impl Doc<'_> {
    pub fn to_msgpack_vec(&self) -> Result<Vec<u8>, Error>;
    pub fn write_msgpack(&self, out: &mut impl std::io::Write) -> Result<(), Error>;
}
```

说明：

- API 以条件编译的 `impl` 块提供；各格式错误类别沿用/扩展现有 `ErrorCode`（新增 `UnsupportedType`、`UnsupportedValue`、`InvalidKeyType`、`ValueOutOfRange`、`InvalidSyntax`），实现时同步更新 `docs/ERROR_CODES.md`。
- 完整值映射、格式限制与错误场景见 `docs/UPGRADE.md` §5.5、§6；核心约束：对象重复键拒绝、深度 ≤ 128、文档 ≤ 4 GiB、无法表示的值显式报错不静默丢失。

**实现现状（0.2.0，详见 `docs/UPGRADE.md` §13）**

- 模块布局：`src/format/mod.rs`（共享长度检查、键唯一性校验、I/O 错误与栈格式化辅助）、`src/format/json.rs`、`src/format/toml.rs`、`src/format/msgpack.rs`，均按各自 feature 条件编译；公开方法以条件 `impl` 块挂载于 `Doc`，不新增公开模块/重导出。
- **JSON**：自有严格 RFC 8259 解析器与确定性紧凑写出器。解析经 `DocBuilder::with_source`：无转义字符串/键直接用 `str_borrowed`/`key_borrowed` 绑定输入偏移（`key_borrowed` 为 crate 内部新增方法），转义结果经解析器复用的暂存 `String` 写入 `aux`（`DATA_AUX`/`KEY_AUX` 标记）；`from_json_owned` 将 `String::into_bytes()` 移入 `Store.owned` 并保留 aux 偏移；输出先校验重复键/不可表示值，再通过通用 sink 直接写 `Vec<u8>` 或 `io::Write`，容量按主缓冲长度 + 节点数预估；整数使用栈上十进制格式化避免 `fmt` 开销。
- **MessagePack**：自有解码/编码器，覆盖全部标准 tag；`from_msgpack` 用借出式 `str_borrowed`/`bytes_borrowed`/`key_borrowed` 零拷贝引用输入；`from_msgpack_owned` 将 `Vec<u8>` 移入 `Store.owned`（偏移不变，无复制）；`map` 键严格限定 `str`/`bin` 并校验 UTF-8，重复键由解析后 `validate_object_keys_unique` 统一判定；输出校验后流式写入，整数最短 tag、`Dec` 固定 `f64` 位型；对象键按 UTF-8 合法性编码为 `str` 或 `bin`。
- **TOML**：解析使用 `toml_edit` 0.22 仅解析特性（`default-features = false, features = ["parse", "unbounded"]`，无 `serde`；通过 `ImDocument::parse` 获取 `Table`/`Item`/`Value` 与源 span，`unbounded` 解除递归限制）；自有词法深度预扫描按 128 容器精确校验数组/内联表/点号键/表头并跳过字符串与注释，深度 >16 时在专用 16 MiB 栈线程中解析以避免小栈溢出；解析结果经 `DocBuilder` 转为 owned `Doc`（日期时间 `to_string()` → 规范化 RFC 3339 `Text`）；写出由自有确定性写出器完成（标量在前、嵌套表/表数组在后，裸键/引号键与转义，表数组 `[[...]]`，混合数组对象报 `UnsupportedValue`）。`from_toml_with_source` 等记录解析器提供的 span（缺失时回退到值/表范围）。
- **资源限制**：格式 API 提供 `from_*_with_limits(..., DecodeLimits)` 变体（JSON slice/owned、MessagePack borrowed/owned、TOML），按节点数/键数/逻辑分配字节（16B 节点 + 8B KeyRef + aux/暂存字节）限制不可信输入，超限返回 `LimitExceeded`；默认接口走 `DecodeLimits::unlimited()` 且仅保留单次布尔分支。
- **测试与基准**：`tests/format_json.rs`、`tests/format_toml.rs`、`tests/format_msgpack.rs`、`tests/format_fuzz.rs` 覆盖往返、映射边界、严格语法、重复键、深度 128/129、零拷贝指针归属、owned 无复制、截断/位翻转/随机字节；`tests/conformance_{json,toml,msgpack}.rs` 提供规范一致性用例与参考实现差分；`tests/property_roundtrip.rs` 提供确定性随机文档属性往返与编辑模型；`tests/format_alloc.rs` 验证分配/零拷贝/writer 失败路径；`tests/toml_scanner.rs` 覆盖 TOML 词法深度扫描；`tests/format_limits.rs` 覆盖资源限制；`tests/error_metadata.rs` 锁定错误码/位置/Display；`benches/formats_bench.rs` 为独立固定语料格式基准（结果 `bench/results/formats_latest.json`、基线 `bench/results/formats_baseline.json`、报告 `docs/FORMAT_BENCHMARK_REPORT.md`），`bench/check_regression.py` 对语料校验和/吞吐/分配数做门禁。
- **发布版本与 MSRV**：0.2.0 起提供；0.4.0 迁移 TOML 解析器并解耦 `serde`；`rust-version = "1.85"`（受核心 `const` 数值转位 API 1.83 与可选 `toml_edit`/测试 dev-dependencies 约束；适用于库及正常依赖，dev-dependencies 如 `zerompk` 需更新工具链）。

### 5.2 统一 `tracing` 故障追溯基线（0.3.0 实现）

> 对应 FastHIL ARCHITECTURE §8.11、REQ-OPS-011、REQ-FLT-008、AC-09 与 ADR 0003；`tracing = "0.1"` 与 `getrandom = "0.4"` 为必需默认依赖，不提供关闭 feature。

**API 与上下文**

- 公开 `TraceContext { trace_id: u128, span_id: u64, trace_flags: u8 }`（`TraceContext::new` 将 0 归一化为 1）及 `with_trace_context(ctx, f)`：线程局部 `Cell<Option<TraceContext>>` + RAII 恢复，无锁、无堆分配、可嵌套；主要用于上层（`fh_rpc`/`fh_core`）向 `fh_data` 注入当前 25 字节 trace context。
- 字段统一：`fh.trace_id`（32 位小写 hex）、`fh.span_id`（16 位小写 hex）、`fh.parent_span_id`（16 位小写 hex，根 Span 不记录）、`fh.trace_flags`（u8，默认 `0x01`）。十六进制格式化到栈上 `[u8; 32]/[u8; 16]` 后以借用 `&str` 传入 `tracing::span!`，热路径零堆分配。
- 根 Span 使用 `getrandom::fill` 生成非零 u128/u64（失败回退为 1）；仅在 `tracing::span_enabled!(Level::TRACE)` 为真时执行。有当前上下文时继承 `trace_id`/`trace_flags` 并设置 `parent_span_id=当前 span_id`，新生成 `span_id`；Span 作用域期间将当前上下文入栈/恢复，嵌套调用自动继承。

**Span 与错误事件**

- Span 均为 `trace` 级：`fh_data.decode`（FhBin 解码公共入口）、`fh_data.encode`（FhBin 编码入口）、`fh_data.from_json`/`to_json`、`fh_data.from_toml`/`to_toml`、`fh_data.from_msgpack`/`to_msgpack`；使用 `#[inline(always)]` 的 `span_enabled!` 热检查 + `#[cold] #[inline(never)]` 的 Span 构造/错误事件慢路径，避免把埋点宏代码内联进编解码热循环。
- 错误路径在返回前于当前 Span 内输出事件：`target="fh_data"`、消息 `"fh_data.error"`，字段 `code`（`ErrorCode::name()` 静态 str）、`pos`（可选 u64）、`operation`、`format`（`fhbin`/`json`/`toml`/`msgpack`）、`bytes`（可选 usize）；`InvalidStructure`/`LengthOverflow`/`InvalidOperation` 为 `error`，其余（语法/UTF-8/重复键/限制/不可表示等）为 `warn`。`record_result` 只在 `Err` 分支调用冷路径，不构造格式化字符串，保留 `Result`/错误码/位置语义。
- 无 subscriber 时 `span_enabled!` 返回 false，跳过随机数与字段构造；`bench/tracing_overhead.py` 在同一 release 测试二进制中测量“Span 检查 + 错误分支”相对实际操作耗时的开销（3 次运行指标中位数，全部 ≤0.13%），并配对基线版本验证分配次数/字节无新增；`bench/check_regression.py` 校验 `bench/results/tracing_overhead.json` 的 ≤1% 与无分配回归门禁。
- 库不依赖 `tracing-subscriber`/exporter、不初始化全局 subscriber、不写 stdout/stderr；测试 dev-dependency 使用 `tracing-subscriber` 验证兼容性，`tests/tracing_contract.rs` 校验 Span 名称/级别/字段、上下文继承/覆盖、错误事件字段/所在 Span、无 subscriber 行为。

### 5.3 0.4.0 通用文档/诊断/摘要/校验/流式底座（已实现）

> 对应 PRD v2.5 FR-11 / AC-14、`docs/REFACTOR_REPORT.md` 与 ADR 0004。领域中立：不引入 FH 信号表/作业/审核 Finding 语义。

- **DocMut prepared 快速路径深度（0.4.2）**：`prepare_value_single` 将空 `Value::Array`/`Value::Object` 转为容器节点后，`insert_prepared`/`set_prepared`/`set_path_prepared` 在写入前按祖先深度执行与 `validate_value` 相同的 128 层检查（`check_prepared_depth`），超出返回 `DepthLimit`，与 `push`/非 prepared 路径一致。
- **JSON 转义 scratch 预算（0.4.2）**：`Parser::reserve_scratch` 在每次追加转义 chunk/字符前按节点/键/aux 占用与 `scratch.capacity()` 检查剩余 `max_alloc_bytes`，并按受预算约束的几何增长 `reserve_exact`；超限立即返回 `LimitExceeded`，不再先无界增长再检查。`check_limits` 按 `scratch.capacity()` 计账。
- **SourceMap（`source.rs`）**：`SourceSpan { byte_start, byte_end, line_start, column_start, line_end, column_end }`（一基行列、列按 Unicode 标量、终点开）与 `LineCol`；`SourceMap` 存储按 `NodeId` 排序的稀疏 `(id, start, end)` 表、行起点表、UTF-8 续字节表与 `source_len`，不保留源文本；`span/span_for_node/span_by_pointer/span_by_path/line_col/memory_bytes/source_len` 查找为二分，内存有界；`line_col` 对越界偏移或落在多字节续字节上的非字符边界返回 `None`。`*_with_source` 仅在 `TRACK=true` 时合成隐式 TOML 表区间；根表始终映射完整源码 `0..source.len()`。JSON/TOML 解析器使用 `const TRACK: bool` 单态化：`<false>` 不构造 `SourceMapBuilder`，`<true>` 记录值 token 区间；`*_with_source` 返回 `(Doc, SourceMap)`。二进制格式无行列映射，以 `Error::position`/`Doc::path_of` 表示字节/节点位置。
- **TOML 资源限制（0.4.4）**：`from_toml_with_limits` 在调用 `toml_edit::ImDocument::parse` 前施加两个独立预检查（有限 `max_alloc_bytes` 时）：(1) 源码总长度硬上限 `max_alloc_bytes * 8 + 262_144` 字节，防止注释/空白填充使解析工作无界；(2) 有效内容启发式上限 `max_alloc_bytes + 4096` 字节，跳过字符串外空白/注释，字符串按估算的解码后字节长度计数（`\uXXXX` 等转义按解码值而非源码长度），避免转义密集合法文档被误拒。转换阶段继续用 `check_toml_limits` 校验节点/键/aux 精确预算。两者定位为输入长度缓解，不是解析器内存硬上限（`toml_edit` 非增量，密集语法 DOM 可能分配输入的数倍）；需要严格解析器内存上限的调用方应额外实施外部输入长度上限。Array-of-Tables span 始终与所有元素表范围联合（覆盖 `[[fruits]]` 后附加的 `[fruits.physical]`）。
- **结构化诊断（`diagnostic.rs`/`diag_path.rs`）**：`Error` 保持 `Copy`（`ErrorCode`+pos+aux）；`Diagnostic<'a>`/`ErrorDetail<'a>` 携带 `ErrorCode`、固定 128 段 `PathStack<'a>`（`Key(&'a [u8])`/`Index(u32)`）、`expected/actual: Option<ValueTag>`、字节区间与可选行列；`Display` 直接将 RFC 6901 pointer 写入 formatter（零堆分配）；`Doc::path_of(node_id)` 与 `Doc::diagnose_error(err, map)` 桥接既有 `Error`（位置视为节点 id）到结构化诊断。`PathStack::write_pointer` 边界检查无分配，`to_pointer_string` 供格式化为字符串；pointer 对非 UTF-8 键使用 `~xx` 无损编码（字面 `~` 统一 `~0`，不冲突），`Doc::pointer`/patch 解析同一编码。源位置映射对点号键生成的代理内联表同样递归合成成员/键区间（`toml_inline_range`/`toml_value_range`）。`PathStack` 相等只比较 `as_slice()`（忽略弹出后的残留槽位）。
- **共享 TraceContext（`trace.rs`）**：0.4.0 在 `TraceContext` 上提供 25 字节小端 `encode()`/`decode()`（`ErrorCode::Truncated` 长度不符）、`LEN`/`WIRE_LEN`、`from_raw`、`is_sampled`、`trace_id_hex`/`span_id_hex`、`format_trace_id`/`format_span_id`、`random_trace_id`/`random_span_id`、`random_root`/`child`；Span 字段构造复用这些 helper（栈上 `[u8;32]/[u8;16]`，无堆分配）。线布局与 `fh_rpc` PREAMBLE 25 字节字段一致；`fh_rpc` 侧采用由 RPC-R02 收尾。
- **merge（`merge.rs`）**：输入 `MergeInput { id, doc, source_map }`（引用文档与 id/可选取自 SourceMap）；将文档转为拥有 `MVal` 树并记录每个值 `Origin { doc_id, span }`；对象递归合并（左成员顺序保持、右侧新成员追加），宽对象（`left*right > 1024`）使用左键 `HashMap` 索引避免 O(m²)，`mval_eq` 对 >32 成员对象排序后线性比较；非对象冲突按 `MergePolicy` 处理：`MergeStrategy::{Overwrite,KeepExisting,Error,AppendArrays}` 或闭包 `Fn(&str, ValueTag, ValueTag) -> ConflictAction`；每次冲突追加 `Conflict { pointer, left, right, left_tag, right_tag }`；最终经 `DocBuilder` 重建 owned `Doc` 与按 `NodeId` 排序的 `OriginMap`。多输入按顺序两两合并；`Error` 策略返回 `KeyExists`。
- **diff/patch（`diff.rs`）**：语义比较使用无需分配的 `node_eq`（对象成员顺序无关，数组按下标，`Dec` 精确比较）；`diff_nodes` 对 ≤32 成员对象线性处理，对宽对象将两侧成员排序后做 O(m log m) merge-join（`node_eq`/`value_eq` 对 >32 成员对象同样排序比较，消除 O(m²)）；数组先处理共有下标、再按升序生成 Added、按降序生成 Removed（保证顺序 patch 下标有效）；`DiffEntry { kind, pointer, old, new }`；`Diff::to_bytes` 输出 `fh_data.diff.v2\0` + 计数 + 每条 kind/pointer/无损值编码字节（v2 起值载荷改为原始字节无损编码，旧 `v1` 的 canonical 前缀载荷不兼容）。`PatchOp::{Add,Remove,Replace}` 在 `Value` 树（`node_to_value`/`value_to_doc`）上先解析 RFC 6901 pointer 再校验旧值/键/下标/容器类型，失败不修改输入；成功重建 owned `Doc`。
- **canonical（`canonical.rs`，规范见 `docs/CANONICAL.md`）**：`CANONICAL_PREFIX = b"fh_data.canonical.v1\0"`；tag 0x00–0x08；`u32` 小端长度；`Dec` NaN→`0x7ff8000000000000`、±0→0；Object 键按原始字节排序并拒绝重复键；Text 校验 UTF-8、Bin 不校验；`CanonicalSink` 抽象支持 `Vec<u8>`/`Sha256`/`StableHasher`/`&mut T`；`StableHasher` 直接用流式 SHA-256 消化规范字节（根数组/标量零分配，对象仅 O(m) 临时排序数组）；`stable_hash` 与 `canonical_bytes` 共享 `write_canonical`。
- **schema（`schema.rs`，`feature = "schema"`）**：`Schema { kind: SchemaKind, default: Option<Value> }`；`SchemaKind::{Any,Null,Bool,Int{min,max},Dec{min,max},Text{min_len,max_len},Bin{...},Enum(Vec<Value>),Array{items,min_items,max_items},Object{properties,required,allow_additional}}`；`Schema::validate(doc, source_map, &mut Vec<Diagnostic>)` 单次遍历收集多个错误（TypeMismatch/ValueOutOfRange/UnsupportedValue/UnsupportedType/KeyNotFound/InvalidUtf8），路径键借用文档/模式，`source_map` 存在时附加字节与行列；`apply_defaults` 递归补齐缺失对象属性并对新插入默认值递归应用嵌套默认（保持既有顺序，追加默认属性）；`JsonSchemaMapping` trait 与 `Schema::to_json_schema` 提供映射扩展点（0.4.4）：合法 UTF-8 `Value::Text`、有效 UTF-8 `TextBytes`、属性键与 required 键使用普通 JSON 转义（`~` 不变）；`Value::Bytes` 输出带类型标记对象 `{"$fh_data":"bytes","hex":".."}`，非法 UTF-8 `TextBytes` 输出 `{"$fh_data":"text_bytes","hex":".."}`，非有限 `Dec` 输出 `{"$fh_data":"dec","value":"NaN"|"inf"|"-inf"}`，与文本/数值类型可区分且与 `value_eq` 一致；非 UTF-8 属性键在 `to_json_schema` 中进入 `x-fh-data-raw-properties`/`x-fh-data-raw-required` 扩展字段，`Schema::try_to_json_schema` 则显式返回 `InvalidUtf8`。输出流式直接写入 `out`，不为转义临时分配 String。对象校验与 `apply_defaults` 对 >32 成员/属性建立 `HashMap` 索引消除 O(m²)。feature 关闭时模块条件不编译。
- **解码/格式 scratch 预算（0.4.4）**：FhBin 嵌套宽对象校验对复用 `slots` 使用 `reserve_exact` 并按 `capacity()*8` 记账，避免 Vec 摊销扩容超出 `max_scratch_bytes`；JSON `reserve_scratch` 峰值同时计入保留 capacity、待复制 aux 字节与待追加 Node(16B)/KeyRef(8B)，并把新 capacity 限制在剩余预算的一半内；JSON/TOML/MessagePack `validate_unique` 的 KeySet 使用剩余 `max_alloc_bytes` 预算。
- **stream（`stream.rs`）**：`DocCursor` 使用 `[Option<Frame>; 129]` 固定栈（每帧 `NodeView`、`next_id`、`remaining`、`child_index`、`path_pushed`）与 `PathStack`，按 `subtree_size()` O(1) 前进到下一兄弟；发出根与每个节点的 `Enter`，容器完成后 `Leave`；`skip_children` 仅在最近 Enter 为容器栈帧时清零剩余，对标量/Leave 为 no-op；`Iterator` 委托 `next_item()`。`DocVisitor`/`walk_doc`/`walk_view` 支持 Continue/SkipChildren/Stop。`DocMemory` 统计 `logical_size`（key payload + text + bin + scalar 负载）、`node_count`/`node_storage_bytes`(16B/节点)、`key_count`/`key_table_bytes`(8B/键表项)/`key_payload_bytes`、`text_bytes`/`bin_bytes`、`primary_bytes`/`aux_bytes`、`total_bytes`；`to_decode_limits()` 与 `DecodeLimits::from_memory_usage` 映射节点/键表预算，并在 `key_count > 32` 时加入宽对象校验 scratch 最坏预算 `(key_count + key_count/2) × 8` 字节、字典去重 scratch 预算 `key_count × size_of::<(u64, &[u8])>()` 字节与外部格式 `validate_unique` KeySet 预算 `(key_count*3/2).next_power_of_two() × 8` 字节；解码器/格式解析器在分配相应 scratch 前校验预算（超限 `LimitExceeded`）。
- **基准与门禁**：`benches/refactor_bench.rs`（`cargo bench --bench refactor_bench`）生成 `bench/results/refactor_latest.json`（基线 `refactor_baseline.json`）；`bench/check_regression.py` 校验 SourceMap 覆盖/开销/内存、流式摘要/遍历零分配、diff/patch 往返与吞吐不退化。结果见 `docs/REFACTOR_REPORT.md`。

## 6. 关键算法

### 6.1 对象键查找

- **小对象（≤ 8 成员）**：线性扫描 children，逐个比较查询键与节点的 `KeyRef` 字节。8 成员对象目标 ≤ 25 ns。比较先用长度过滤再 `memcmp`。
- **大对象（> 8 成员）**：`ObjectIndex`——显式构建的开放寻址表，建表时对每个键用 FNV-1a 哈希找桶；查询时哈希查询键，桶内按 (hash, 字节) 比较。无堆分配于查询热路径（`ObjectIndex` 自身拥有表）。未建索引时 `get_key` 仍线性查找（`build_indexes(min_members)` 可批量建表）。
- **`insert`/`insert_new` 键去重**：根对象用无假阴性 64 位键 bloom 先排除新键，命中/非根对象成员数 ≤ 32 线性检查（先比长度）；> 32 使用时维护的 `WideCache` 开放寻址索引（O(1) 均摊），重复判断以字节精确比较兜底。
- 键表不重编号（3.2），因此删除成员无需改任何 `Node.key`。

### 6.2 编辑操作

- **宽对象编辑索引缓存**：`DocMut` 内维护可选惰性 `WideCache`（仅当对象 >32 成员且发生查找/编辑时建立）；槽位记录 `(hash, key_index, node_id)`，在插入/删除/替换/移动路径增量更新或失效，避免重复宽对象编辑的 O(m²) 线性扫描；`freeze()` 丢弃缓存，不改变节点表/键表/字节缓冲布局。 `WideCache` 以 `Box` 惰性分配，避免膨胀 `DocMut` 本身；根对象另有 `root_key_bloom` 快速路径。

定位：`find_child(parent, pos)` 沿 `next_sibling` 走 O(pos)；`find_key(object, key)` 线性或哈希。路径编辑先解析路径并沿栈下行，同时记录祖先节点下标栈（深度 ≤ 128，栈上数组），用于回写 `subtree_size`/`child_count`。

- **插入子树**（数组 `insert_at` / 对象新增键）：新节点序列长度 s（含根，及其全部后裔）插入到父容器的子区间内指定前序位置；`nodes.drain/insert` 平移 O(n)（或尾部追加 O(1) 当插入位置是容器末尾或根数组末尾——常见构造场景）；随后沿祖先栈 `subtree_size += s`、`child_count += 1`。新增字节追加到 `buf` 尾部，`KeyRef` 追加到 `keys` 尾部并有新节点 `key` 指向它。
- **删除**（`remove`/`remove_key`):找到子树区间 `[i, i+size)`，`nodes.drain` 移除，`child_count -= 1`，祖先 `subtree_size -= size`；保持相对顺序、不留空洞、不留不可达节点（整棵子树移除，PRD BR-02）；遗留 `KeyRef` 条目无害。
- **upsert（`insert`）**：键存在则先计算旧子树大小 size_old，原地以新值替换：新值子树 size_new 与旧值等长时可直接覆盖节点区间；否则 drain 旧区间/insert 新区间并调整祖先 `subtree_size += size_new - size_old`，`child_count` 不变，键顺序不变（BR-01/BR-12）。
- **`take`/`take_key`**：移除子树并返回其值的 owned 副本（`Value`），避免借用 `mut` 文档内部的引用。
- **原子性**：能前置检查的（存在性、类型、下标、深度）在修改前全部检查；内部不变量操作不失败。错误返回时原状态不变。
- **深度与规模**：插入前沿祖先栈计算当前深度，新子树深度不得使总深度超过 128；`nodes.len()` 与缓冲上限检查后返回 `LimitExceeded`。

复杂度：单次编辑 O(深度 + 被移动的节点数)；典型小文档足够快；大文档中部的频繁插入/删除 O(n) 是扁平前序布局的固有代价，符合 PRD 6.1 不做"固定内部布局细节"约束，必要时可通过构造器重建。

### 6.3 `freeze` / `to_mut` / `to_mut_shallow`

- `DocMut::freeze(self)`：`Store`（nodes/keys/owned）移动进 `Doc`，无复制无重排，产出全不变量满足；固定 3 次分配来源（nodes/keys/blob）在构造阶段发生，freeze 本身不新增分配。`DocMut::compact()` 可压缩归还/替换后遗留的 blob 字节（节点表中已无不可达节点）。
- `Doc::to_owned()`：复制节点表、键表与主/辅缓冲（整体备份），返回 `Doc<'static>`。
- **`Doc::to_mut()`（深拷贝）**：按先序复制节点表，并把所有 Text/Bin/键字节复制进自有 `buf`，O(节点 + 字节)，与源缓冲是否借用无关；文本或键非法 UTF-8 时返回 `Err(InvalidUtf8)`（不做 lossy 替换，避免静默改值）。
- **`Doc::to_mut_shallow()`（浅拷贝）**：复制标量值，容器复制为**空容器**（不递归复制子节点），同样返回 `Result`（非法 UTF-8 报错）。这对应 PRD "深拷贝与浅拷贝转换"的两种语义。
- **不提供 `into_mut` 移动式转换**：跨表示移动会破坏借用语义，复用走 `DocMut::into_builder()` / `DocBuilder` 的缓冲归还接口。

### 6.4 校验接口

- **普通校验 `validate`**：检查内部结构不变量——根存在且为节点 0；每个容器的 `child_count` 与 `subtree_size` 与前序结构一致；节点下标、`subtree_size` 不越界；子区间不重叠无空洞；所有 Text/Bin/Key 偏移在对应缓冲范围内；`key` 索引有效；深度 ≤ 128；`flags` 保留位为 0，`TEXT_VALIDATED` 仅允许出现在 `Text` 节点，`DATA_AUX`/`KEY_AUX` 仅用于对应字节/键引用；节点数 ≤ `u32::MAX`。O(n)、无分配。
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

- **职责边界**：数值文本解析/格式化是标量级辅助接口（供 serde 互操作与上层自定义格式集成，PRD FR-05）；核心 FhBin 不依赖文本文档格式，JSON / TOML / MessagePack 作为默认构建启用的格式适配 API 设计见 §5.1 与 `docs/UPGRADE.md`（YAML 等其他文本格式不提供）。
- **`Int`（i64）**：解析按字节手动扫描（无分配、无 String）：符号、数字累加用 `checked_mul/checked_add`，越界返回 `ParseIntOverflow`（覆盖 `i64::MIN/MAX` 边界）。FhBin 的 zigzag varint 覆盖 `i64` 全范围。
- **`Dec`（f64）文本转换**：解析用 Rust `core` 的 `str::parse::<f64>()`（正确舍入）；格式化对有限值使用核心最短往返格式化（`Display` 最短且可往返），不分配（写进调用方缓冲）或使用栈上缓冲；`-0.0` 保留符号位。
- **非有限值与下溢**：
  - **数字文本解析拒绝非有限结果**：`1e999` 等解析为 `±inf` 的文本、非有限字面量（`NaN`/`inf` 等）均返回 `NumberOutOfRange`；下溢为 `0` 但有效数字非零（如 `1e-400`）同样返回 `NumberOutOfRange`（丢精度拒绝）。
  - **值模型与 FhBin 保留位型**：`DocMut::dec(f64)` / 构造器允许任意 `f64`（含 `NaN`、`±Inf`），FhBin 按 IEEE-754 位型 8 字节小端原样编码，不规范化 NaN（见 4.3）；`-0.0` 符号位保留。
  - **标量文本格式化约定**：有限值走最短往返格式化；非有限值按 IEEE 文本名称输出（`NaN`、`inf`、`-inf`）。核心不做文本文档输出与 `null` 映射；serde 与格式适配目标对非有限值的表示由对应格式规则决定（JSON 格式适配拒绝非有限 `Dec`，TOML 映射 `nan`/`inf`，见 `docs/UPGRADE.md`）。
- 类型不匹配：转换接口返回 `None`，便捷取值返回约定默认值（0/0.0/false）。`as_i64()` 对超出 i64 范围的 `Dec` 按浮点饱和语义处理（如 `1e300` → `i64::MAX`、`NaN` → `0`）。

### 6.7 比较与哈希

- 类型不同即不相等（BR-05）。
- `Text`/`Bin` 按字节比较；`Array` 顺序敏感；`Object` 默认顺序无关（按成员集合比较），`eq_ordered` 要求顺序一致。
- **`Dec` 比较**：**精确比较**——`a == b || (a.is_nan() && b.is_nan())`（IEEE `==` 使 `-0.0 == +0.0`；NaN 视为相等以保证 `PartialEq` 自反）。不使用 `EPSILON`/相对误差容差（容差相等不满足传递性，无法满足等价关系与哈希一致性）；`Doc`/`NodeView` 只实现 `PartialEq`，**不实现 `Eq`**。PRD FR-04.2 已同步规定为精确比较。
- 哈希实现（与上述相等语义一致，FR-04.4）：编解码器一致、无堆分配；对 `Dec` 先规范化（`-0.0` → `+0.0`、任意 NaN → 固定位型）再哈希，保证 `-0.0`/`+0.0` 哈希相同、所有 NaN 哈希相同；`Object` 顺序无关哈希按成员哈希组合去序（异或累加 + 成员数混合，避免排序分配），`Hash for NodeView` 与 `eq` 一致；字符串/键哈希用确定性 FNV-1a 风格（不引入外部 crate，种子固定）。
- **对象相等比较的分配例外（已决说明）**：`Hash` 实现全程无堆分配；`NodeView`/`Doc` 相等比较的常见同序路径（`object_eq_ordered_quick`）无堆分配，≤32 成员对象线性匹配也无分配。成员数 >32 且成员顺序不同的对象比较当前使用 O(m) 临时 `Vec` 做哈希排序以维持 O(m log m) 精确匹配（精确集合相等在无辅助空间下无法同时保持亚二次时间）；`eq_ordered` 始终无分配。该例外已同步至 PRD FR-04.4，如需彻底零分配需接受 O(m²) 或引入外部工作区接口，另行评审。

## 7. 错误模型与安全边界

- `Error` 为 `Copy` 的轻量结构（`ErrorCode` + `pos: u32` + 可选辅助字段），不含 `String`/`Box`；`Display` 时才根据 code/pos 生成详细文本，热路径不构造消息。`ErrorCode` 标记 `#[non_exhaustive]` 以支持未来扩展（FR-06：可扩展枚举；注意对下游 match 的约束会在格式规范中说明）。提供公开构造函数支持自定义格式复用/集成。
- **无 panic 保证**：所有面向输入的 API（decode、validate、路径解析、数值解析、serde）对任意字节输入只返回 `Result`/`Option`；内部索引访问使用 `get` 并转换为错误，或使用已由前置不变量保证的受检路径；`unsafe` 仅在内部必要处使用且需安全证明（公开 API 不得要求调用方 `unsafe`）；实现为纯安全 Rust，不使用 `unsafe`。
- **算术安全**：所有偏移/长度加法用 `u64`/checked 运算，防止 u32 回绕导致越界；所有切片索引前校验范围。
- **资源边界**：解码、校验、遍历对内存用量的上界与输入成线性（节点数 ≤ 输入字节数）；深度栈定长 128；变长整数最多 10 字节；无无限循环（所有循环前进至少 1 字节或栈帧出栈）。
- 大端目标：编译期 `#[cfg(target_endian = "big")] compile_error!(...)`。

## 8. 性能设计要点与指标映射

### 8.1 热路径技术与对应目标

| 操作 | 关键设计 | PRD 6.2 指标 |
|---|---|---|
| FhBin 编码 | 单遍前序写、标量/对象成员内联快循环、键字典采样前 48 成员键（FNV-1a，不做全量预扫描）、字典缓存 + 短键内联比较、缓冲复用输出、长度回填不二次扫描 | ≥ 1.0 / 2.0 GB/s |
| FhBin 解码 | 单遍线性扫描、标量数组快循环、小根对象快路径、根节点容量预估 + 冷路径自适应增长、写入 16B 节点、无 UTF-8 校验、固定栈、≤4 分配、宽对象复用哈希集合判重 | ≥ 200 M 节点/s；数据 ≥ 2.4 GB/s；目标 250 M |
| 对象键查找（8 成员） | 连续 `nodes` + `keys` 内联、长度先行过滤、短键 `memcmp` | ≤ 25 / 12 ns |
| 大对象键查找 | `ObjectIndex` 哈希表、O(1) 均摊 | ≤ 80 / 40 ns |
| 顺序遍历 | 对 `&[Node]` 简单下标循环；迭代器在 release 下展开同构 | ≥ 150 M 节点/s |
| 子树跳过 | `i + subtree_size` 一次读 + 加法 O(1) | ≤ 10 / 5 ns |
| 标量取值 | `nodes[i]` 索引 + tag 匹配 + 位域提取，无 `Result` | ≤ 2 / 1 ns |
| 小数组随机访问 | 沿 `subtree_size` 跳 i 次 | ≤ 15 / 8 ns（i ≤ 8） |
| 可变文档构造 | 根对象标量快路径 + 根键 bloom + Vec 追加；常见末尾追加 O(1)，`WideCache` 保持宽对象编辑 O(1) 均摊 | ≥ 10 / 15 M 对象/s |
| 追加式构造 | 追加式写节点、紧凑 `[NodeId;128]` 栈、容器子计数就地维护；复用模式零分配；无逐键临时分配 | 新建 ≥ 10/15 M；复用 ≥ 15/25 M 对象/s |

### 8.2 基准结果与偏差说明

基准已落地并可复现（`cargo bench`，固定语料，单线程，`--release`/bench profile：`lto="thin"`、`codegen-units=1`，7 次测量取中位数；完整环境、版本与结果见 `bench/results/latest.json` 与 `bench/results/baseline.json`，可读汇总见 `docs/BENCHMARK_REPORT.md`）。本机参考环境：Apple M5 Max / 128 GiB / macOS Darwin 27.0.0 / rustc 1.95.0。

PRD 6.2 全部指标达到达标线（AC-08）：典型文档 FhBin v2 编码 **3.76 GB/s**（复用 3.75 GB/s；达标线 ≥1.0，目标 ≥2.0）；解码 **270.4 M nodes/s**、3.57 GB/s（达标线 ≥200 M nodes/s 且 ≥2.4 GB/s，目标 ≥250 M nodes/s）；8 成员键查找 ~9.2 ns、大对象索引查找 ~8.2 ns、顺序遍历 ~8,091 M nodes/s、子树跳过 ~0.28 ns、标量取值 ~0.24 ns、小数组随机访问 ~1.7 ns；`DocMut` 构造 **17.3 M 对象/s**、`DocBuilder` 新建 **17.9 M 对象/s**、复用 **37.7 M 对象/s**，全部达到目标。

PRD 6.3 MessagePack 对照（`rmp-serde` + `rmpv` + `zerompk`，同一语料与进程，全部取三者最优数）：编码吞吐比中位 **1.341×**（达标 ≥0.90×，目标 ≥1.00×）、解码吞吐比中位 **3.835×**（达标 ≥1.50×，目标 ≥2.00×）；高键重复语料载荷为最优实现的 **0.238×**（减少 76.2%）；其余语料载荷比中位 **1.004**（达标 ≤1.05；`deep_nested` 1.093 为 v2 残余取舍）；小文档编码/解码延迟加速 **1.627× / 1.696×**（目标均 ≥1.20×）；所有单个语料编码吞吐比 ≥1.061×、解码 ≥1.418×。EiData 同进程对标（3-run median）见 `docs/BENCHMARK_REPORT.md`：v2 载荷 `small` -23%、`config_1m` -11%、`large_*` -11%；`strings_1m`/`wide_10k` 编解码 1.17×/1.36×、1.15×/1.17×，`config/large` 编码 1.26×~1.27×、解码 1.07×~1.20×，`small` 解码 1.28×（328 B / 2 次），`strings_1m` 解码分配 288 KB；仅 `ints_100k` 编码约 0.881× 仍有小幅残余差距。

**分配约束**：访问热路径零分配；解码 ≤ 4 次（`tests/alloc_count.rs` 覆盖典型/字典/8000 键宽对象/>1M 节点/嵌套宽对象/畸形巨大根计数/混合借出源）；`DecodeLimits` 可在不受信任输入场景限制节点/键/逻辑分配字节上限（默认不限制且走无额外分支路径）；编码按节点数与字节负载预估输出容量，动态字节写入使用分块 helper，字典缓存命中短键内联比较；`bench/check_regression.py`、`bench/run_eidata_compare_median.py` 与 `bench/run_bench_gate.sh` 固化基线与回归门禁，CI 在无外部 EiData 仓库时显式跳过 EiData 段。

## 9. 测试与基准计划

（与 PRD D3–D5、AC-01～AC-14 对齐）

- **单元测试**：每个模块内部的边界与算法测试（varint 极值/最短性、位域打包、路径解析、数值解析溢出与边界、哈希一致性）。
- **属性/往返测试**：随机生成文档（各类型、深浅嵌套、宽对象、空容器、标量根、转义/非 UTF-8 键、非法 UTF-8 文本）→ encode → decode → 与原文等价；再编码字节完全一致（确定性）。equivalence 按 PRD 比较规则（含顺序无关/顺序相关）。
- **畸形输入/模糊测试**：对合法编码做截断、位翻转、长度篡改、错误版本/标志、重复键、超深嵌套、越界偏移、非最短 varint、尾随数据；断言返回 `Err`、不 panic、无越界（`tests/fhbin.rs` 与确定性种子 `tests/fuzz_smoke.rs` 覆盖随机字节/变异/结构化畸形）。`tests/golden.rs` 锁定 FhBin v2 内联与字典两种 golden 字节向量（非规范 tag 拒绝由 `tests/fhbin.rs` 覆盖）；`tests/alloc_count.rs` 覆盖小对象/宽对象/大文档/畸形分配预算。
- **编辑/构造器测试**：每个编辑操作前后不变量（validate 全通过）、顺序、子树整体移除、失败不改变状态；`DocBuilder` 与 `DocMut` 构造同构文档结果一致（AC-06）；借出式写入的偏移正确性与 `source` 越界拒绝。
- **性能基准**：固定语料（典型配置、大文档、宽对象、深层嵌套、数值密集、字符串密集）；`--release`、`lto="thin"`、`codegen-units=1`、单线程；多次取中位数结果写 `bench/results/latest.json`；对 4 个待补项先建基准再实现优化。
- **分配测试**：访问热路径零分配、解码 ≤ 4 次分配、复用构造零新分配（可用计数分配器在测试构建中验证）。
- **feature 矩阵**：默认构建（`formats`，不含 `serde`/`schema`）`cargo test`、`cargo test --no-default-features`、单独/组合格式 feature、`schema`、`serde` 测试；格式功能往返、映射边界、错误、畸形输入与零拷贝测试已覆盖（AC-12/AC-14）；新增 `tests/refactor_*`、`tests/trace_context.rs`、`tests/schema.rs` 覆盖 0.4.0 底座。
- **校验与安全**：`validate`/`validate_strict` 对人为破坏的内部状态能检出；大端目标编译失败（可用交叉编译检查）。
- **已决语义回归测试**（锁住第 12 章决策）：`Dec` 精确比较（`-0.0 == +0.0`、NaN == NaN、纳秒级差异不等）；FhBin 对 `-0.0`/`NaN`/`±Inf` 位型逐位往返；数字解析对 `1e999`/`1e-400` 返回 `NumberOutOfRange`；标量文本格式化非有限值输出（`NaN`/`inf`/`-inf`）；`to_mut()` 对非法 UTF-8 文本/键返回 `InvalidUtf8`、`to_mut_shallow()` 容器置空；`DocBuilder` 重复键由 `validate_strict()` 检出；字典启用与内联两种编码形态均可解码；尾随/声明外多余字节被拒绝。

## 10. 里程碑与模块对应

| 阶段 | 主要模块 | 完成标志 |
|---|---|---|
| M0 数据模型与扁平布局 | `node.rs`、`doc.rs` 导航、`validate.rs` 骨架 | 结构不变量与基础访问成立 |
| M1 FhBin 编解码 | `fhbin/*`、`decode/encode` | 往返、确定性与畸形输入测试通过 |
| M2 访问、查询与对象索引 | `doc.rs`、`path.rs`、`index.rs`、`num.rs` | 访问语义与性能达标 |
| M3 编辑与构造器 | `doc_mut.rs`、`builder.rs` | 编辑语义、freeze、复用与吞吐达标 |
| M4 数值、比较、可选 serde | `num.rs`、`doc.rs` 比较、`serde/` | 功能验收通过 |
| M5 性能调优与基准门禁 | `benches/`、`fhbin` 优化、分层阈值复核 | 第 6 章指标达成或偏差受控 |
| M6 格式支持 API（已实现） | `format/*`、`error.rs`、feature 声明 | 默认构建包含三类格式 API 与依赖；导入导出、映射与错误测试通过；`--no-default-features` 无格式/serde 依赖（保留 tracing 基础依赖） |
| M7 格式性能与加固（已实现） | `format/*` 零拷贝优化、格式基准与 fuzz | JSON / MessagePack 零拷贝与格式基准完成；feature 矩阵与畸形输入测试通过 |

## 11. 风险与应对（实现视角）

| 风险 | 设计应对 |
|---|---|
| 扁平前序插入/删除平移 O(n) | 追加/末尾常见路径摊还 O(1)；批量编辑建议重建；文档明确复杂度 |
| `Doc` 无内部可变缓存与惰性 UTF-8 校验的取舍 | 仅在可变对象上缓存校验位；`Doc` 每次校验或由调用方先做 `validate_strict` |
| 解码输出小于输入（压缩）导致偏移回绕/截断 | 所有长度/偏移加法 checked，输入边界严格校验 |
| 借用源缓冲的生命周期难度 | 偏移模型 + `'src` 绑定；`decode_owned` 拥有输入；API 明确标注生命周期 |
| 大对象重复键检查 O(m²) | 成员数 ≤ 32 线性/栈上两两比较；> 32 用可复用开放寻址 `KeySet`（hash32 + 字节精确比较，O(m) 期望） |
| 浮点容差破坏等价关系 | 已决：`Dec` 精确比较（`-0.0 == +0.0`、NaN 视为相等），不做容差；仅实现 `PartialEq` |

## 12. 已决问题（本项目既定决策）

> 以下 7 项为本项目对原设计草案开放问题的既定决策；相关设计已同步到上文对应章节。

1. **`Dec` 相等语义 vs 哈希一致性** → **采用精确比较**：`a == b || (a.is_nan() && b.is_nan())`（IEEE `==` 下 `-0.0 == +0.0`；NaN 视为相等）。原相对误差/容差方案废除（不满足传递性，无法与哈希一致）；不提供 `eq_approx`。`Doc`/`NodeView` 只实现 `PartialEq`、不实现 `Eq`。可选 `Hash` 与精确语义一致（先规范化 `-0.0`/NaN 再哈希）。PRD FR-04.2 已同步规定为精确比较。
2. **非有限浮点输出约定** → **数字解析拒绝非有限结果**（`1e999` → `NumberOutOfRange`；`1e-400` 下溢丢精度同样拒绝）；值模型与 FhBin **原样保留 IEEE 位型**（不规范化 NaN）；**标量文本格式化对非有限值输出 `NaN`/`inf`/`-inf`**（本库不提供文本文档输出，不做 JSON 风格 `null` 映射）；`-0.0` 保留符号位。
3. **`to_mut()` 的"浅拷贝"语义** → `to_mut()` 为**显式深拷贝**，文本或键非法 UTF-8 时返回 `Err(InvalidUtf8)`（不做 lossy 替换）；`to_mut_shallow()` 复制标量、容器复制为**空容器**；两者返回 `Result`。删除原草稿的 `into_mut` 解释；复用走 `DocMut::into_builder()` / 缓冲归还。
4. **键字典与宽对象索引的启用阈值** → 键字典：`node_count < 128` 内联；否则采样前 **48 个成员键**用 FNV-1a 判重，有重复启用字典，全互异退回内联；字典按首次出现顺序、位于节点流之后、单遍编码。对象查找：**≤ 8 成员线性**，> 8 成员显式建 FNV-1a 开放寻址索引（`build_indexes(min_members)` 批量入口）；重复键查重/解码唯一性：**≤ 32 线性、> 32 可复用开放寻址 `KeySet`**（O(m) 期望；解码器 ≤8 成员解析时增量判重、>8 解析后统一校验）。以上为本项目默认参数，M5 基准复核；基准数据支持时再调整阈值。
5. **附加数据段当前版本的合法形态** → 采用可选段演进规则（flags 标记 + 长度前缀，按长度跳过）：`EXTRA` 置位时按 `extra_len` 校验边界并整段跳过（内容不透明、不解释）；**规范编码器永不产生非空附加段**（`EXTRA`/`extra_len` 恒为 0）；未知 flag 位必须为 0 并拒绝。
6. **是否增加极短字符串/小整数内联变体** → **不增加**。保持 `tag + payload` 简单规范：布尔已由 tag 内联、小整数由 zigzag varint 自然压缩为 1–2 字节；不为极短字符串引入额外内联编码。若未来确需变更，递增 `version`，不在同版本扩展 tag。
7. **解码输入是否允许尾部多余数据** → **不允许**：`total_len == input.len()`，节点流/字典/附加段必须精确耗尽声明长度，声明之外的任何字节都报错。拼接/流式场景由调用方按头部 `total_len` 自行切分后再传入。
8. **外部格式支持定位（v1.3 设计，0.2.0 实现）** → JSON / TOML / MessagePack 作为默认构建启用的格式支持 API（`default = ["formats"]`，可用 `default-features = false` 裁剪掉格式依赖），不改变核心 FhBin 行为与核心性能；无法表示的值显式报错；完整决策、映射与实施记录见 `docs/UPGRADE.md`。

---

*文档结束。实现与本文设计不一致时，以 PRD 需求为准并同步修订本文档。*
