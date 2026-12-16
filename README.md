# fh_data

**fh_data** 是一个面向无 schema 文档数据的高性能通用数据树库，纯 Rust 实现：以 **扁平 DOM + 零拷贝解码** 为核心，提供自定义紧凑二进制格式 **FhBin**，以及高性能访问、编辑与追加式构造能力。

- 高性能为项目优先考量的第一目标，并以可重复基准持续验证（结果见 `bench/results/latest.json`）
- 纯 Rust 安全实现，不要求调用方使用 `unsafe`；仅支持小端目标
- 可选 `serde` 互操作（feature = `"serde"`，P2，不作为性能关键路径；关闭时零额外依赖）
- 不提供文本数据格式（JSON/TOML/YAML 等）解析或生成；仅保留标量级数值文本解析/格式化辅助接口

## 值类型

| 类型 | 含义 |
|---|---|
| `Null` | 空值 |
| `Bool` | 布尔值 |
| `Int` | 有符号 64 位整数（`i64`） |
| `Dec` | IEEE-754 双精度浮点；FhBin 按位型原样逐位往返（保留 `-0.0` 与 `NaN` 位型） |
| `Text` | 逻辑 UTF-8 文本（惰性校验，对外只暴露合法 `&str`；原始字节始终可读） |
| `Bin` | 任意字节串（由 API 构造或 FhBin 解码产生，与 `Text` 无隐式转换） |
| `Array` | 有序数组 |
| `Object` | 有序、键唯一映射（保持首次插入顺序，按字节精确比较；键可为任意字节） |

## 核心能力

- **只读文档 `Doc<'a>`**：`Send + Sync`、不可 `Clone`（副本 `to_owned()`、共享 `Arc<Doc>`）；零拷贝解码（`decode` / `decode_owned`）；按类型取值、下标/键/路径（`a.b[2]`）与 RFC 6901 指针查询、遍历、对象索引（`object_index` / `build_indexes`）、普通/严格校验、子树编码（`encode_node_fhbin`）、比较与哈希；`to_mut()` 深拷贝、`to_mut_shallow()` 浅拷贝、`into_builder()` 归还缓冲、`shrink_to_fit()` 容量收缩。
- **可变文档 `DocMut`**：`Send`（不 `Sync`）；`push`、`insert_at`、`insert`（upsert）、`insert_new`（冲突报错且不修改容器）、`insert_text`/`insert_bytes`/`insert_int`/`insert_dec`/`insert_bool`（借用标量/文本/字节直接写入，免去 `Value::Text(String)` 临时分配）、`set`、`set_path`、`remove`、`remove_key`、`take`、`take_key`、`compact`（清理死字节/未引用键并收缩容量）、`shrink_to_fit`、`into_builder()` 归还缓冲、`freeze()`（移动向量，无复制/重排）；标量数组便捷构造 `int_array`/`dec_array`/`f32_array`/`bool_array`；宽对象（>32 成员）编辑使用惰性哈希索引缓存，避免重复线性查重退化。
- **追加式构造器 `DocBuilder<'src>`**：`begin_*`/`end_*`/`key`/标量写入；普通写入与借出式写入（`with_source` + `str_borrowed`/`bytes_borrowed`）；`reset()`、`recycle()`、`recycle_mut()` 缓冲复用（归还缓冲经 `Doc::into_builder()` / `DocMut::into_builder()`）；构造器不做键唯一性检查（由 `validate_strict()` 检出）。
- **FhBin 编解码**：紧凑确定性格式、单遍迭代解码（定长栈、深度上限 128）、键字典自适应压缩、严格输入校验。完整字节布局与校验规则见 [docs/FHBIN_SPEC.md](docs/FHBIN_SPEC.md)。
- **数值辅助**：`parse_i64`/`parse_f64`（拒绝非有限结果与下溢丢精度）、`format_i64`/`format_f64`（最短往返表示；非有限值输出 `NaN`/`inf`/`-inf`）。
- **错误**：`Result<T, Error>`；`Error` 为 `Copy`、无堆分配，携带 `ErrorCode` 与可选位置；`ErrorCode` 为 `#[non_exhaustive]`；`DocMut::text`/`text_bytes`/`bytes` 与数组便捷构造对超限长度返回 `LengthOverflow`；完整错误码与位置约定见 [docs/ERROR_CODES.md](docs/ERROR_CODES.md)。
- **比较与哈希**：类型不同即不等；`Dec` 精确比较（`-0.0 == +0.0`、`NaN == NaN`，无容差）；`Object` 默认顺序无关，`eq_ordered` 要求顺序一致；`Hash` 与相等语义一致。`Doc`/`NodeView` 只实现 `PartialEq`，不实现 `Eq`。

### 简短示例

```rust
use fh_data::{decode, DocBuilder, DocMut, Value};

let mut b = DocBuilder::new();
b.begin_object().unwrap();
b.key(b"device").unwrap();
b.str("sensor-1").unwrap();
b.key(b"values").unwrap();
b.begin_array().unwrap();
b.int(1).unwrap();
b.dec(2.5).unwrap();
b.end_array().unwrap();
b.end_object().unwrap();
let doc = b.finish().unwrap();

let bytes = doc.encode_fhbin().unwrap();
let decoded = decode(&bytes).unwrap();
assert_eq!(decoded.get_path("values[1]").unwrap().as_f64(), Some(2.5));

let mut m = decoded.to_mut().unwrap();
m.insert(0, b"online", Value::Bool(true)).unwrap();
let frozen = m.freeze();
assert_eq!(frozen.get_path("online").unwrap().as_bool(), Some(true));
```

## 可选 serde 互操作

启用方式：`features = ["serde"]`（默认关闭，关闭时库无任何第三方依赖）。

- 为 `Doc` / `DocView` / `NodeView` 提供 `Serialize`；为 `Doc<'de>` 提供 `Deserialize`（经 `DocBuilder` 构造，产出 owned 文档；生命周期绑定输入）。
- 支持标量根、空容器、深层嵌套（受深度 128 限制）、转义键与对象顺序保持。
- 反序列化字节串经 `visit_bytes`/`visit_byte_buf` 产出 `Bin`；序列化 `Bin` 调用 `serialize_bytes`。**文本类格式（如 JSON）可能把字节串表示为数字数组或拒绝非 UTF-8 键/文本，属于目标格式的有损/不支持表示，非性能关键路径**。
- `Text` 含非法 UTF-8 时序列化返回错误；非有限浮点值的表示由目标格式决定（例如 `serde_json` 将非有限值写为 `null`）。

## 限制与未包含

- 仅支持小端目标；单文档上限 4 GiB（`u32` 长度字段）；嵌套深度上限 128。
- FhBin 为单一确定格式，仅接受当前版本（`version = 1`），不做跨版本兼容解析，也不承诺与外部二进制格式兼容。
- 不提供内存池/Arena API、节点级引用共享与 SIMD 加速（纯安全标量实现）。
- 不提供 YAML、Lua 绑定、HTTP/WebSocket 或具体业务协议；不提供文本文档格式解析/生成。
- 扁平前序布局下数组随机下标访问为 O(i)（不承诺大数组 O(1)）；访问热路径零分配、不 panic（越界/类型不符返回 `None` 或约定默认值）。

## 性能

基准固定语料、单线程、`--release`/bench 构建（`lto = "thin"`、`codegen-units = 1`）、7 次测量取中位数；本机结果（Apple M5 Max，macOS，rustc 1.95.0）记录于 `bench/results/latest.json`，并与 `rmp-serde`、`rmpv`、`zerompk` 三个主流 MessagePack 实现按同一语料对照（**所有对照取三者最优数**：载荷取最小、吞吐取最大、延迟取最小）：

| 指标 | 达标线 | 目标 | 实测（参考） |
|---|---:|---:|---:|
| FhBin 编码（典型文档） | ≥ 1.0 GB/s | ≥ 2.0 GB/s | **3.82 GB/s**（复用 3.81） |
| FhBin 解码（典型文档） | ≥ 200 M nodes/s 且 ≥ 2.4 GB/s | ≥ 250 M nodes/s | **256.3 M nodes/s**，3.47 GB/s |
| 对象键查找（8 成员） | ≤ 25 ns | ≤ 12 ns | **8.9 ns** |
| 大对象索引查找 | ≤ 80 ns | ≤ 40 ns | **7.9 ns** |
| 顺序遍历 | ≥ 150 M nodes/s | 更高 | **8,169 M nodes/s** |
| 子树跳过 | ≤ 10 ns | ≤ 5 ns | **0.24 ns** |
| 标量取值 | ≤ 2 ns | ≤ 1 ns | **0.25 ns** |
| 小数组随机访问（i ≤ 8） | ≤ 15 ns | ≤ 8 ns | **1.5 ns** |
| 可变文档构造（典型小对象） | ≥ 10 M/s | ≥ 15 M/s | **17.0 M/s** |
| 追加式构造（新建 / 复用） | ≥ 10 / ≥ 15 M/s | ≥ 15 / ≥ 25 M/s | **17.3 / 35.5 M/s** |

与 MessagePack 对照结论（详见 `bench/results/latest.json` 与 [docs/BENCHMARK_REPORT.md](docs/BENCHMARK_REPORT.md)，基线取三实现最优值）：编码吞吐比中位 **1.464×**（达 ≥1.00× 目标）、解码吞吐比中位 **3.291×**（达 ≥2.00× 目标）；高键重复语料载荷体积减少 **73%**；小文档编码/解码延迟分别快 **1.69× / 1.52×**（均达 ≥1.20× 目标）；其余语料载荷体积比中位 **1.01**。相对 EiData 0.4.0 同进程对标：`strings_1m`/`wide_10k` 解码 **1.21× / 1.16×**、`small` 解码 **1.21×**（分配 328 B / 2 次），`strings`/`numbers`/`config`/大规模编码 1.01×~1.23×（`wide_10k` 编码 0.995× 处于波动边界）；递归遍历、子节点迭代与构造热路径均达到 ≥0.85× 目标（详见基准报告）。FhBin v2 体积优化评估见 [docs/adr/0001-fhbin-v2-format.md](docs/adr/0001-fhbin-v2-format.md)（暂缓实施，v1 字节不变）。

## 测试与开发

```bash
cargo build
cargo test                                   # 核心测试（默认关闭额外依赖）
cargo test --features serde                  # 含 serde 互操作测试
cargo test --no-default-features             # 关闭可选 feature
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo bench                                  # 单线程 release 基准与 MessagePack 对照
cargo run --example basic                    # 端到端 API 示例
python3 bench/check_regression.py            # 基准回归门禁（PRD 指标、MessagePack 目标、EiData 基线；--skip-eidata 可跳过外部对标）
```

CI（`.github/workflows/ci.yml`）执行 fmt、clippy、examples 构建与 feature 矩阵测试；无外部 EiData 仓库时基准门禁显式跳过 EiData 段并校验已提交的基准制品。

测试覆盖 AC-01～AC-11：FhBin 往返与确定性、畸形/截断/位翻转输入、零拷贝与分配预算、访问/路径/索引、编辑原子性与不变量、构造器/借出式写入/缓冲复用、比较/哈希/数值边界、深层与大规模、serde 往返、UTF-8 惰性语义。

## 文档

- `docs/PRD.md`：需求基线（数据模型、功能需求、性能目标、行为规格、验收标准）
- `docs/DESIGN.md`：技术设计（数据结构、内存布局、FhBin 设计、API 形态与关键算法）
- [docs/FHBIN_SPEC.md](docs/FHBIN_SPEC.md)：FhBin 格式规范（字节布局、校验规则与版本演进，唯一事实源）
- [docs/BENCHMARK_REPORT.md](docs/BENCHMARK_REPORT.md)：基准测试报告（PRD 6.2 / 6.3、MessagePack 对照与 EiData 对标，含结论与复现方法）
- [docs/OPTIMIZATION_PLAN.md](docs/OPTIMIZATION_PLAN.md)：基于对标结果的优化改进方案（问题根因、方案、优先级、验收指标与实施阶段）
- `bench/results/latest.json` / `bench/results/baseline.json`：完整原始指标、环境快照与基线（含 MessagePack 对照逐语料结果）；`bench/results/eidata_compare_baseline.json` 为优化前 EiData 对标基线
