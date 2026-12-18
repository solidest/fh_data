# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 项目概览

`fh_data` 是一个面向无 schema 文档数据的高性能通用文档数据树库，**纯 Rust** 实现：

- **扁平 DOM**：节点存于连续数组、`u32` 索引寻址、前序布局；数组随机下标访问为 O(i)
- **零拷贝**：解码后 `Text` / `Bin` / 对象键直接引用输入缓冲
- **FhBin**：自定义紧凑二进制格式（版本 2、单一格式、输出确定、仅当前版本；v1 已移除，不做 v1 兼容）
- `serde` 互操作（feature 开关，非性能路径）
- 外部格式支持 API（JSON / TOML / MessagePack，已实现，见 `docs/UPGRADE.md`；**默认构建包含三类 API**，`default = ["formats"]`；0.4.0 起与 `serde` 解耦（`toml` 使用 `toml_edit` 最小解析特性，`json`/`msgpack` 无第三方依赖；`serde` 需显式启用；`schema` 可选且零第三方依赖）；可通过 `default-features = false` 关闭格式/serde/schema 依赖）
- 统一 `tracing` 故障追溯基线（0.3.0 起必需默认依赖 `tracing`/`getrandom`，不通过 feature 关闭；无 subscriber no-op、不初始化全局 subscriber、不写 stdout/stderr；trace 级 Span/错误事件固定字段 `fh.trace_id`/`fh.span_id`/`fh.parent_span_id`/`fh.trace_flags`；见 `docs/adr/0003-tracing-baseline.md`）
- 0.4.0 通用底座：`SourceMap`/`Diagnostic`/`PathStack`（`source.rs`/`diagnostic.rs`）、多文档 `merge`/来源/`diff`/`patch`（`merge.rs`/`diff.rs`）、`canonical_bytes`/`stable_hash` 与流式摘要（`canonical.rs`，规范 `docs/CANONICAL.md`）、可选 `schema` 批量校验（`schema.rs`，feature `schema`）、零分配 `DocCursor`/`DocVisitor`/`DocMemory`（`stream.rs`）、共享 25 字节 `TraceContext` helper（`trace.rs`）；见 `docs/adr/0004-refactor-0.4.md`、`docs/REFACTOR_REPORT.md`

**当前状态**：核心库、测试与基准已实现并通过全部验收项；JSON / TOML / MessagePack 格式支持 API 已实现（0.2.0，默认构建启用）；统一 `tracing` 故障追溯基线已实现（0.3.0）；0.4.0 重构底座（SourceMap/诊断、merge/diff/patch、canonical 稳定摘要、可选 schema、格式/serde 解耦、流式访问与内存核算）已实现。动手前先读 `docs/PRD.md`（需求基线：里程碑 M0–M7、行为规格 BR-01～BR-21、验收标准 AC-01～AC-14）、`docs/DESIGN.md`（技术设计：数据结构、内存布局、FhBin 设计、API 形态与关键算法）、`docs/FHBIN_SPEC.md`（FhBin 格式规范，唯一事实源）、`docs/UPGRADE.md`（格式支持升级方案与实施记录）、`docs/CANONICAL.md`（规范化摘要规范）与 `docs/REFACTOR_REPORT.md`（0.4.0 重构实施/验收）。

## 常用命令

```bash
cargo build
cargo test                                   # 全部测试
cargo test <test_name>                       # 单个测试
cargo test --features serde                  # serde 互操作测试
cargo test --no-default-features             # 关闭格式/serde/schema 可选 feature（保留 tracing 基础依赖）
cargo test --no-default-features --features schema  # 可选 schema 校验测试
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo bench                                  # 基准（单线程、--release）
```

基准须使用 `--release`、单线程、取多次测量中位数（PRD 6.2）；结果记录到 `bench/results/latest.json`。与主流高性能 MessagePack 库的对照基准须遵守 PRD 6.3 的对照要求（同一语料、同一构建配置并记录环境与版本）。

## 对 AI Agent 的约束

以下是对本项目工作方式的要求，优先级高于一般开发习惯。

### 1. 性能优先的设计原则

- **性能是功能取舍的第一排序依据**（PRD 6.1）。设计/实现任何 API 或数据结构前，先明确它在编解码、访问、构造热路径上的成本；有多个可行方案时默认选可验证更快的那一个，并给出基准理由。
- **热路径零分配、不 panic**：访问/查询路径不得产生堆分配、不得 panic；可用 `None` 或约定默认值的，不要返回 `Result` 或引入分支开销大的错误路径。
- **零拷贝是硬要求**：解码后的 `Text`、`Bin`、对象键必须直接引用输入缓冲；不要无故 `to_vec()`、`String::from_utf8().unwrap()`、克隆或复制。需要复制时（如转义、需要自有缓冲）走显式的内部独立缓冲。
- **减少中间层**：编解码、构造路径避免不必要中间缓冲、临时容器与逐节点/逐键分配；`DocBuilder` 直接写入内部结构；`freeze()` 避免全量复制与重排；缓冲区复用接口尽量零新分配。
- **警惕复杂度退化**：大对象去重、宽对象查找、删除成员等路径不得出现 O(m²)；小对象用线性查找、大对象用对象级索引，阈值以基准数据确定。
- **不为性能牺牲安全**：性能优化不得违反纯安全 Rust（公开 API 不接受 `unsafe` 要求）、仅小端、单文档 ≤ 4 GiB、深度 ≤ 128、无锁/无全局可变状态、输出确定这些硬约束。
- **不做非目标**：不引入 SIMD、内存池/Arena API、节点级引用共享、跨版本 FhBin 兼容、外部二进制格式兼容；不要引入重量级依赖或抽象层进核心热路径。JSON/TOML/MessagePack 格式适配按升级方案进入默认构建（`default = ["formats"]`），但必须保持 feature 可裁剪（`default-features = false` 时仅保留必需的 `tracing` 故障追溯基础依赖）与模块隔离，不进入核心 FhBin/访问/构造热路径；serde 语义不变且 0.4.0 起需显式启用（格式 feature 不传递启用 serde）；`tracing`/`getrandom` 为必需基础依赖，热路径仅在 `trace` 级/`span_enabled!` 后埋点且无 subscriber 开销 ≤1%。
- **性能改变必须可度量**：不凭猜测改动内部布局、算法或分配策略；改完必须有基准数据支撑。

### 2. 测试的全面性

- 每个功能/修复都必须有对应测试，且映射到 PRD 的验收标准（AC-01～AC-11）。没写测试不算完成。
- 测试覆盖要求（至少）：
  - **往返**：多类文档 FhBin 编码→解码等价；编码结果确定（重复编码字节一致）。
  - **边界**：`i64::MIN/MAX`、超出 i64 范围报错、浮点有限值文本往返精度、`Dec` 位型逐位往返（`-0.0`/`NaN`/`±Inf`）、空值/空容器/标量根、深度 128 与 129、大文档规模、对象键更新不改变顺序。
  - **畸形输入/鲁棒性**：截断、越界、错误版本、非法结构、重复键、VarInt 溢出、孤儿节点、尾随数据等一律返回 `Err` 且不 panic、不越界、不返回部分文档；模糊/位翻转测试覆盖任意字节输入。
  - **UTF-8 语义**：非法 UTF-8 不得以 `&str` 漏出，但原始字节访问可用；`Text` 可含 `U+0000`；`Bin` 与 `Text` 不隐式转换。
  - **编辑与不变量**：upsert/insert_new 冲突不改容器、删除移除整棵子树且不留空洞且保持相对顺序、非法操作不破坏原状态、`freeze()` 保持全部不变量、缓冲区复用/历史编辑不影响结果（BR-12）。
  - **访问语义**：下标、键、路径、查询、遍历、对象索引；越界/类型不符返回 `None`。
  - **错误**：错误类别完整、可复用构造、轻量不堆分配；不因错误路径 panic 或泄漏资源。
  - **配置矩阵**：默认构建（包含 `formats`，不含 `serde`/`schema`）、`--no-default-features`（不含格式/serde/schema 第三方依赖，保留 tracing/getrandom 基础依赖）、单独/组合格式 feature、`schema`、`serde` 均须测试；0.4.0 新能力（SourceMap/诊断、merge/diff/patch、canonical 流式摘要、schema、流式访问/内存核算）均有测试与零分配/基准门禁；serde 往返覆盖标量根、空容器、深层嵌套、转义键、字节串。
  - **比较与哈希**：相等语义（`Dec` 精确比较：`-0.0 == +0.0`、`NaN == NaN`，无容差）、顺序无关/`eq_ordered`、与相等一致的哈希；哈希零分配、同序/小对象比较零分配，乱序大对象（>32 成员）允许 O(m) 临时工作区（见 `docs/DESIGN.md` 6.7）。
  - **零分配**：为访问热路径与复用路径写分配计数测试或等价的可验证断言（设计约定解码 ≤ 4 次分配，见 `docs/DESIGN.md` 4.5）。
- **禁止弱化测试**：不得删除、跳过（`#[ignore]`）或放宽断言来让测试变绿；不得只为迎合实现而改测试期望。测试与 PRD 冲突时先核对 PRD 并说明。
- **完成前必须自己跑过**：运行全量测试（含 feature 组合）、clippy、fmt；如实报告失败项与输出，不做"应该通过"的假设性结论。

### 3. 以测试为基准的优化改进策略

1. **先有基准再优化**：改动前先跑基线并保存数据（多次取中位数，PRD 6.2 条件：单线程、`--release`；构建配置在报告间保持一致）；无基线不做"优化"。
2. **先剖析再动手**：用 profiling 定位真实热点，不优化冷路径；一次只改一个变量，保证前后可归因。
3. **改一处、测一轮**：每次优化后必须运行全量功能测试 + 相关基准，确认语义不变、输出仍确定；正确性回归优先于性能收益。
4. **前后对比入档**：在 `bench/results/latest.json`（或提交说明）记录改动前后关键指标；PRD 6.2 的达标线/目标是判定依据（编码 ≥1.0 GB/s、解码 ≥200 M 节点/s、键查找、顺序遍历、子树跳过、标量取值、随机访问、构造吞吐等）。
5. **退化即阻断**：关键路径相对基线明显退化时，阻断合入或给出书面说明；不得以含糊说辞带过。
6. **保持可复现**：语料固定、脚本可重复运行；不要为了让指标达标而改语料、调测量参数或挑最优次数（除 PRD 规定的统计口径外）。
7. **测试驱动修复与改进**：修 bug 先写能复现失败的测试；优化若改变内部布局/算法，先补充相应正确性与边界测试，再动实现。
8. **性能收益必须可解释**：报告要说明测什么、怎么测、提升/退化多少、为什么；不报告未经验证的数字。

## 架构与关键约束

- **值类型**：`Null`、`Bool`、`Int`(i64)、`Dec`(f64/IEEE-754)、`Text`(逻辑 UTF-8，惰性校验，对外只暴露合法 `&str`)、`Bin`(任意字节)、`Array`(有序)、`Object`(有序、键唯一，保持首次插入顺序，按字节精确比较)。
- **所有权模型**：`Doc<'a>` 只读、`Send + Sync`、不实现 `Clone`（副本用 `to_owned()`，共享用 `Arc<Doc>`）；`DocMut` 拥有数据、`Send` 不 `Sync`；节点视图为绑定文档生命周期的轻量 `Copy` 引用。
- **编辑语义**：`DocMut` 提供 `insert`(upsert)、`insert_new`(冲突报错且不改容器)、`insert_at`、`push`、`remove`/`remove_key`/`take`/`take_key`、`set`，删除须移除整棵子树且不留空洞；`freeze()` 避免全量复制与重排。
- **构造器**：`DocBuilder` 只追加流程，直接写入文档内部结构；支持缓冲区归还复用与借出式零拷贝写入（登记外部缓冲区偏移与长度绑定源缓冲）。
- **FhBin 编解码（version 2）**：紧凑自适应头部（10/14/18B）、FixInt/短容器/短文本/短字节单字节 tag；同一文档编码结果确定且唯一，非规范 tag 形式必须拒绝；解码校验头部、长度/偏移、变长整数边界、容器结构、单根节点、无孤儿/多余尾数据、对象键唯一；支持可选 `DecodeLimits` 资源限制（默认不限制）；畸形输入返回 `Err` 不 panic；深度 > 128 拒绝。
- **错误**：统一 `Result<T, Error>`，错误类型轻量、可复制、无堆分配，携带位置与类别；详细位置信息仅在格式化显示时计算。
- **平台硬约束**：仅小端目标（大端编译期报错）；单文档 ≤ 4 GiB；嵌套深度 ≤ 128；纯安全标量实现，不做 SIMD，不引入内存池/Arena 或要求调用方 `unsafe` 的公开 API；无锁、无全局可变状态、输出确定。

## 文档职责与同步规则

- `README.md`：产品概览、值类型与限制摘要
- `docs/PRD.md`：需求基线（数据模型、功能需求、性能目标、行为规格、验收标准）
- `docs/DESIGN.md`：技术设计（数据结构、内存布局、FhBin 设计草案、API 形态、关键算法与已决问题）；与 PRD 冲突时以 PRD 为准并同步修订
- `docs/FHBIN_SPEC.md`：FhBin 字节布局、校验规则与版本演进的唯一事实源
- `docs/UPGRADE.md`：JSON / TOML / MessagePack 格式支持升级方案与实施记录（API、feature 策略、映射规则、实施决策与阶段清单）
- `docs/FORMAT_BENCHMARK_REPORT.md`：格式适配基准报告（固定语料、吞吐/分配、主流实现对照）
- `docs/adr/0003-tracing-baseline.md`：统一 `tracing` 故障追溯基线决策（字段口径、必需依赖、上下文注入、性能门禁）
- `docs/adr/0004-refactor-0.4.md`：0.4.0 诊断/合并/摘要/schema/流式/feature 解耦决策
- `docs/CANONICAL.md`：`fh_data.canonical.v1` 规范化形式与测试向量（唯一规范）
- `docs/REFACTOR_REPORT.md`：0.4.0 任务状态、基准与验收/阻塞记录
- 需求变更须同步更新 README 与验收标准；实现与文档不一致时，先修订文档并说明理由。
