# fh_data 优化改进方案

| 项 | 内容 |
|---|---|
| 文档日期 | 2026-12-16 |
| 依据 | `docs/BENCHMARK_REPORT.md`（合并版基准测试报告）、`bench/results/latest.json`、`bench/results/eidata_compare.json` |
| 基线版本 | `fh_data` 0.1.0 |
| 适用目标 | 保持 PRD 硬约束（纯安全 Rust、小端、无锁、确定性、≤4 GiB、深度 128）前提下的性能与内存优化 |
| 基线环境 | Apple M5 Max / 128 GiB / macOS Darwin 27.0.0 / rustc 1.95.0；release (`opt-level=3`、`lto="thin"`、`codegen-units=1`)；单线程 |

> 说明：本方案中的“当前值”均来自同进程对标基准 `bench/eidata_compare`（与 EiData 0.4.0 同语料、7 次中位数）或仓库基准 `bench/results/latest.json`。所有优化项在落地前须先补充复现测试与基线数据，落地后必须跑全量功能测试、分配计数测试、feature 矩阵、clippy/fmt 及对应基准，不得以优化为由弱化测试断言或改语料。

## 0. 优化目标总览

| 优先级 | 优化项 | 当前短板（对 EiData 或 MessagePack 对照比值，fh_data÷对照） | 目标 |
|---|---|---|---|
| **P0** | 宽对象解码唯一性校验（含 inline 宽对象） | `strings_1m` 解码 0.419×、`wide_10k` 0.395× | 解码达到 EiData 的 ≥0.85×（同口径），分配字节明显下降 |
| **P0** | 解码容量预估与分配字节 | `large_64m` 解码分配 251.7 MB vs 153.0 MB；`strings_1m` 1.43 MB vs 0.26 MB | 典型/字符串/宽对象解码分配字节 ≤ 1.5× 实际节点/键字节；典型与 64 MB 解码分配次数 ≤4 |
| **P1** | 标量/整数数组解码与编码快路径 | `numbers_1m` 解码 0.709×、`ints_100k` 编码 0.697× / 解码 0.893× | 纯整数/数值数组编解码达到 EiData 的 ≥0.85×，且保持通用路径校验完整 |
| **P1** | 容器密集/大规模编码路径 | `config_1m` 编码 0.828×、`large_8m` 0.837×、`large_64m` 0.832× | 编码吞吐达到或超过 EiData 的 ~0.95×（同口径） |
| **P1** | 新建 `DocMut` / `DocBuilder` 热路径 | `DocMut` 小对象 0.710×、7 节点 0.654×；`DocBuilder` 新建 0.852× / 0.824× | 新建构造达到 EiData 的 ≥0.85×；复用保持当前 1.19× 优势 |
| **P2** | 递归遍历/子节点迭代与 `NodeView` 大小 | 递归遍历 0.573×、100k 子节点迭代 0.689×；`NodeView` 72 B vs `NodeRef` 16 B | 递归遍历/子节点迭代 ≥0.85×，同时保留 `iter_nodes()` 扁平遍历优势 |
| **P1** | MessagePack 6.3 弱项（三实现最优基线） | 编码中位比 0.935×（目标≥1.00×）；`wide_object` 解码 0.601×；`small_doc` 解码加速 1.081×（目标≥1.20×）；`typical_config`/`repeated_keys` 编码 0.843×/0.645× | 编码中位比 ≥1.00×；`wide_object` 解码 ≥0.85×；`small_doc` 解码加速 ≥1.20×；详见 §1.7（复用 §1.1/§1.3/§1.4 优化），不改变 v1 载荷形态 |
| **P2** | 基准门禁与对标回归 | 尚未把 EiData/MessagePack 对照纳入 CI 基线 | 固化 `bench/results/eidata_compare.json` 与 `latest.json` 基线，关键指标退化 >5%~8% 阻断 |
| **P2** | 文档/覆盖补齐 | 测试 60 vs 248；docs 5 vs 18（含 ADR/迁移/测试计划） | 补齐分配/畸形/大数据回归用例，建立 ADR 与优化记录；不改变 PRD 非目标 |

**核心判断**：FhBin 与 EiBin 载荷体积已经几乎相同（字典文档 FhBin 小 2.2%，其余持平），与 MessagePack 对照的体积偏差也集中在 `deep_nested`/`numeric_dense`/`small_doc`（v1 简单 `tag+varint` 设计取舍），差距主要在**实现热路径**而非格式设计。PRD 6.2 全部达标线通过（`DocMut` 构造 11.873、`DocBuilder` 新建 14.339 未达 15 M/s 目标；解码 246.524 M nodes/s 在 250 目标边界波动）；以下方案以 FhBin version 1 语义/字节输出完全不变、同时改善 EiData 对标与 MessagePack 6.3 目标为前提。

## 1. 问题分解与根因定位

### 1.1 宽对象解码慢（P0，最大收益）

**证据**

| 语料（键特征） | 节点 | 解码比 Fh/Ei | 解码分配字节 Fh / Ei | 备注 |
|---|---:|---:|---:|---|
| `strings_1m`（8000 互异键，内联） | 8,001 | **0.419×** | 1.43 MB / 0.26 MB | 宽对象排序判重 + 容量高估叠加 |
| `wide_10k`（10k 互异键，内联） | 10,001 | **0.395×** | 0.64 MB / 0.31 MB | 同上；对照 MessagePack 最优解码比 0.601× |
| `config_1m`（键重复，字典启用） | 97,501 | 0.999× | 3.39 MB / 2.34 MB | 已走 fast_dict，差距主要在容量/其他热点 |

**根因**

1. `strings_1m`/`wide_10k` 采样 48 个成员键全互异 → 编码器按规则使用**内联键**（`dict_flag = 0`）；解码时对象成员数 >8，`track_dup` 关闭，解析结束后走 `validate_wide_object_keys_unique()`。
2. 当前 `validate_wide_object_keys_unique()`：
   - 遍历对象所有直接子节点，逐个通过 `view.node_key_bytes()` 取键并计算 FNV-1a；
   - 构造 `Vec<(u64, &[u8])>`（一次堆分配 + 10k 元素写入）；
   - `sort_unstable_by` 以 `(hash, key bytes)` 排序，比较器在哈希冲突时调用键字节比较；
   - 排序后 `windows(2)` 相邻比较。复杂度 O(m log m)，但常数大（排序分支多、slice 比较非内联、临时 Vec 写入）。
3. EiData 对宽对象使用更紧凑的哈希/位图判重路径（其 `src/eibin.rs` 中 `WIDE_OBJECT` 路径），解码主循环另有标量/容器快路径，整体快 2.4×~2.5×。
4. 该慢路径同时拖累 `validate_strict()`（`validate_object_keys_unique()` 对 >32 成员同样排序）与未来宽对象编辑校验。

**优化方案（保持 O(m) 期望时间与确定性输出）**

- **方案 A（推荐）：开放寻址哈希表增量判重**
  - 在解码扫描期间，当读入 `Object` 且 `child_count > 8` 时，为其建立/复用一个开放寻址集合：
    - 每个槽位保存 `(hash: u64, node_or_key_ref: u32)` 或紧凑打包 `(hash32: u32, key_off/idx: u32)`（64 位/槽），容量 ≥ 2×child_count 的 2 次幂；键比较仅在同哈希槽命中时执行完整字节比较（保证碰撞下正确性）。
    - 哈希在读取 keyref（内联键字节或字典 KeyRef）时顺带计算，避免二次遍历节点/键表。
    - 宽对象可能嵌套：用解析帧栈中的对象帧记录“宽对象校验表”起始游标，或维护每个宽对象的表（深度 ≤128，但宽对象嵌套通常少；可用单个可复用表 + 每帧序号，或在对象结束时统一校验）。
    - 最简实现（先不侵入每帧）：保留解析后置校验，但把排序改成 **单遍开放寻址表**，复用预分配的 `Vec<Slot>`（仅首个宽对象分配一次），哈希已在一次扫描中计算；复杂度 O(m) 期望，比较次数显著下降。
    - 对 `dict_flag` 且 `dict_unique && keys.len() <= 64` 的文档，可将小对象快速位图判重扩展为宽对象：记录每个对象已见字典下标的位图/哈希集合；但 `strings_1m`/`wide_10k` 是内联键，不是主要收益点。
  - 内存控制：槽位表按对象最大 `child_count` 预留上限，但复用同一 `Vec<Slot>`；分配次数 ≤4 预算内（nodes、keys、scratch 最多各一次；宽对象场景无字典 keys 预分配）。
  - 校验入口统一：`validate_wide_object_keys_unique()`（解码）与 `validate_object_keys_unique()`（严格校验）共享同一 `KeySet` 实现，保持错误码 `DuplicateKey` 与位置语义。
- **方案 B（辅助）：在节点流解析时直接判重**
  - 在 `Object` 帧上记录 `first_member`/`child_count`；成员键与节点一起到达。对 `child_count > 8` 的对象使用可复用 `KeySet` 在线插入，重复立即返回 `DuplicateKey`（更早失败，省去后续解析）。
  - 优点：完全消除第二遍节点遍历；缺点：解析循环增加分支与状态，需避免拖慢小对象/字典路径（仅在 `child_count > 8 && !fast_dict` 分支启用）。
  - 若实测 A 已满足目标，优先 A（改动小、风险低）；若仍有差距再做 B。

**改动位置**：`src/validate.rs`（新增可复用 `KeySet`，替换宽对象排序路径）、`src/fhbin/decode.rs`（`has_wide_object` 后置校验或在线钩子）、测试 `tests/scale.rs` / `tests/fhbin.rs` 增加宽对象唯一性/碰撞/重复键用例。

**验收指标**

- `strings_1m`、`wide_10k` 解码 JSON 等价 MB/s 达到 EiData 的 ≥0.85×（当前 0.419×/0.395×，目标至少 ~1.8×~2.4× 提升）。
- 保持 `tests/fhbin.rs` 全部畸形/重复键测试通过；新增 10k 宽对象重复键（首/中/尾/相邻/首尾）与 FNV 碰撞构造测试；确定性输出字节不变；解码分配次数不增（宽对象场景仍 ≤4）。
- 回归 `bench/results/latest.json` 中 PRD 6.2 解码指标不退化。

### 1.2 解码容量预估与分配字节（P0）

**证据**

| 语料 | 节点数 | FhBin 解码分配（次数 / 字节） | EiBin 解码分配（次数 / 字节） | 分配字节放大（Fh/Ei） |
|---|---:|---:|---:|---:|
| `small` | 15 | 2 / 552 B | 3 / 744 B | 0.74× |
| `strings_1m` | 8,001 | 3 / 1.43 MB | 4 / 0.26 MB | **5.6×** |
| `wide_10k` | 10,001 | 3 / 0.64 MB | 4 / 0.31 MB | **2.1×** |
| `numbers_1m` | 60,001 | 2 / 2.85 MB | 3 / 1.44 MB | **2.0×** |
| `ints_100k` | 100,001 | 3 / 5.49 MB | 3 / 2.40 MB | **2.3×** |
| `config_1m` | 97,501 | 3 / 3.39 MB | 4 / 2.34 MB | 1.45× |
| `large_8m` | 780,001 | 3 / 27.7 MB | 4 / 18.7 MB | 1.48× |
| `large_64m` | 6,375,001 | 5 / 251.7 MB | 4 / 153.0 MB | 1.64× |

**根因**

- 头部校验后以 `initial_nodes = node_len / 8 + 8`（上限 1M；超过后由 Vec 增长）预分配节点表；键表首次遇到对象成员键时按相同估算预留。
- 字符串/长文本密集文档的 `node_len` 包含大量字符串负载字节，节点数远小于 `node_len/8`（`strings_1m` 每节点约 50 字节），导致节点/键表容量高估 2~6 倍；同时键表容量也按同一公式高估。
- `large_64m` 节点数超过 1M 上限后发生 Vec 增长（分配事件 5 次，超过设计约定 ≤4）。
- 宽对象校验的临时缓冲（§1.1）叠加分配字节。

**优化方案**

1. **分档估算节点数**：
   - 在 `decode_into` 中基于 `node_len` 与文档特征估算初始容量：
     - 小文档/低节点密度：可先采样/统计头部与前若干字节的 tag 分布？更简单可用 `node_len` 分档：`< 64KB` 用 `/4`，`64KB..16MB` 用 `/8`，大文档仍 `/8` 但移除 1M 硬上限或提高上限到实际节点估算（避免 ≥64MB 文档二次增长导致 5 次分配）。
     - 更好的低成本方法：**从 node_len 与字典/键数量估算**——字典模式已知 `dict key` 数量但对节点数帮助有限；仍建议以基准矩阵调参而非单一公式。
   - 目标：`large_64m` 等大文档分配次数 ≤4，同时避免 1M 节点以上文档的多次 realloc。
2. **键表按需/联动预留**：
   - 键表初始容量不直接等于 `node_len/8+8`；可按节点容量的一部分（例如 `min(nodes_cap, node_len/8+8)` 仍过大）或首次出现对象时按该对象成员数试探；允许一次增长（总分配预算 ≤4：nodes 1、keys 1、scratch 1，允许其中一次 realloc）。
   - 对字符串密集/宽对象：若首对象成员数很大，可直接按已见 `child_count` 预留键表，而不是按 `node_len`。
3. **限制/收紧节点表过度容量**：
   - 对 `node_len` 很大但实际节点少的文档，初始容量过高浪费 RSS；可考虑在解析一定比例后（如解析到 25% 节点流字节时已知实际节点数/字节比）`shrink_to_fit` 或提前按需扩展策略；避免无条件缩容的拷贝成本（仅在估算偏差阈值 >2× 时触发）。
   - 或评估分块/两段容量策略，但**不得引入第二遍完整扫描**破坏解码吞吐。
4. **分配预算测试扩展**：现有 `tests/alloc_count.rs` 仅覆盖典型/字典文档；补充字符串密集（8000 键）、宽对象、64MB 级文档（或按比例缩小到 1M+ 节点）分配次数/字节断言（次数 ≤4，字节 ≤ 实际节点+键+必要 scratch 的合理倍数）。

**改动位置**：`src/fhbin/decode.rs`（容量估算、keys 懒预留、宽对象 scratch 生命周期）、`tests/alloc_count.rs`、`bench` 新增内存/分配指标。

**验收指标**

- `large_64m` 解码分配次数 ≤4；所有语料解码分配字节相对实际节点表+键表 `16N + 8K` 的放大系数 ≤2.0×（当前 strings 5.6×、wide 2.1×、numbers 2.3×、ints 2.3×、large64 1.64×+临时缓冲）。
- 解码吞吐不退化（`bench/results/latest.json` 典型文档 ≥200 M nodes/s、≥2.4 GB/s；`eidata_compare` 各语料不低于本轮基线的 95%）。

### 1.3 标量/整数数组编解码快路径（P1）

**证据**

| 语料 | 编码 Fh / Ei (MB/s) | 编码比 | 解码 Fh / Ei (MB/s) | 解码比 |
|---|---:|---:|---:|---:|
| `numbers_1m`（混合 int/dec 数组） | 5,561 / 5,818 | 0.956× | 3,223 / 4,545 | **0.709×** |
| `ints_100k`（纯整数数组） | 2,316 / 3,324 | **0.697×** | 1,959 / 2,194 | 0.893× |

**根因**

- 通用解码状态机对每个节点执行：帧顶检查/出栈、`parent_is_object` 分支、keyref 分支、tag 分支、节点构造、节点 push；标量数组（尤其纯 `Int`）无需键/对象逻辑。
- 通用编码遍历对每个节点执行帧栈、`rel>0` 父对象键判断、tag 分支与 varint 写入；纯数组无键/字典逻辑。
- EiData 的列式 Kinds 便于识别纯标量/纯整数数组并走专用快路径；FhBin 的 tag 在流中交错，但同样可以对连续标量 tag 做专门循环。

**优化方案**

- **解码快路径**：
  - 在解析到 `Array`（`tag 0x07`）且父帧非 Object 时，进入数组子节点循环；在循环中检测常见标量序列：
    - 纯 `Int` 连续段：`while remaining > 0 && input[pos] == 0x03` → 直接 varint/zigzag 解码并 `nodes.push(Node::int(..))`，不经过帧栈分支/键分支，更新帧计数；
    - `Dec`（`0x04`）与 `Text`/`Bin` 同理可合并连续段，或对 `0x03|0x04` 做二路小循环；
    - 数组内含子容器时退出快路径回到通用循环（保持状态一致）。
  - 保持所有边界校验（`pos < node_end`、varint 规范、深度、结构闭合）与错误码语义；快路径只减少分支与栈操作，不省略校验。
  - 节点表预留容量在进入快路径时不必改变；避免 `nodes.push` 的重复容量检查可提前 `reserve`。
- **编码快路径**：
  - 当子树范围内节点无键（非 Object 成员）且父为 Array 时，对连续标量节点直接写 `tag + payload`，跳过帧栈查找；Object/键字典分支保持不变。
  - `encode_fhbin_into` 复用输出缓冲；确保输出字节与通用路径逐字节一致（用现有确定性测试覆盖）。
- **风险**：FhBin 形态固定，快路径必须保持“非最短 varint 拒绝”等严格校验；不得因快路径漏检畸形输入/尾随/深度；新增 `tests/fhbin.rs` 畸形数组用例（截断 varint、长度越界、子节点计数不匹配、嵌套容器打断快路径）。

**改动位置**：`src/fhbin/decode.rs`（数组标量内循环）、`src/fhbin/encode.rs`（连续标量写路径）、基准 `benches/bench.rs` 与 `bench/eidata_compare` 增加纯标量/数值数组用例。

**验收指标**

- `numbers_1m` 解码 ≥0.85× EiData，`ints_100k` 编码/解码 ≥0.85× EiData；`bench/results/latest.json` 无回归。
- 编码输出与优化前逐字节一致（固定语料 + 随机属性测试）。

### 1.4 容器密集/大规模编码路径（P1）

**证据**：

- 对 EiData：`config_1m` 编码 0.828×、`large_8m` 0.837×、`large_64m` 0.832×、`ints_100k` 0.697×（FhBin 载荷略小但编码耗时高 17%~30%）。
- 对 MessagePack 三者最优：汇总编码吞吐比 **0.935×**（达标线 ≥0.90×，目标 ≥1.00× 未达）；`typical_config` 0.843×、`repeated_keys` 0.645× 受键字典哈希/查找影响，`numeric_dense` 0.932×、`string_dense` 0.935×、`wide_object` 0.941× 接近 0.94×。

**根因**

- 编码循环在每节点执行 `View::node_key_bytes`、帧顶 `remaining` 检查/递减、`parent_is_object` 分支、输出 `Vec` 写入、字典 `intern`（启用字典时）、`out.extend_from_slice` 多次调用；容器密集/大文档中帧管理与键字典热路径开销累积。
- `encode_new` 输出缓冲预估（`nodes.len()*16+64`）在混合文档可能低于实际输出（如 `config_1m` 输出 565KB，节点 97.5k×16≈1.56MB 足够；实际无 realloc；但 `DictBuilder` 初始 slots=32 需多次扩容，字典文档 8 种键虽小，但 intern 每次成员都哈希/探测）。
- EiBin 列式 Kinds/整数快路径在容器/整数密集场景占优。

**优化方案**

- 为字典模式的键查找加入**键字节缓存/直接哈希预计算**：成员节点已持有键字节位置，直接计算一次 FNV 并查表；避免重复 `view.node_key_bytes` 与 `DictBuilder.intern` 内部重复哈希。
- 优化编码状态栈：用局部变量缓存当前父帧，减少 `frames[sp-1]` 重复加载；为 `remaining` 归零弹出采用即时 pop 或分支预测友好的显式状态；避免在非 Object 父帧下执行键路径分支。
- 减少 `out` 写方法调用开销：对固定小负载（tag、varint、bool）直接写入，避免多层 `extend_from_slice`；输出缓冲预留按节点类型统计或更高性价比的启发式，避免大文档 realloc。
- 大文档可评估按节点表分块/批量写入，但保持确定性字节输出。
- 先以 `large_64m`/`config_1m` 剖析定位（火焰图/计时分段），一次只改一个变量并用基准验证。

**改动位置**：`src/fhbin/encode.rs`（编码主循环、DictBuilder、输出缓冲估算）。

**验收指标**：`config_1m`/`large_8m`/`large_64m` 编码达到 EiData ≥0.95×（当前 0.83×）；MessagePack 编码吞吐中位比 ≥1.00×（当前 0.935×）、`repeated_keys`/`typical_config` 编码比 ≥0.90×；FhBin 载荷字节不增加，PRD 6.2 编码保持 ≥1.0 GB/s / ≥2.0 GB/s。

### 1.5 新建构造热路径（P1）

**证据**

| 基准 | fh_data | EiData | 比值 |
|---|---:|---:|---:|
| `DocMut` 构造 5 标量字段（不含 freeze） | 12.07 M/s | 17.01 M/s | 0.710× |
| `DocMut` 构造+freeze 5 标量 | 11.68 M/s | 16.05 M/s | 0.728× |
| `DocMut` 构造+freeze EiData 7 节点形状 | 10.24 M/s | 15.66 M/s | 0.654× |
| `DocBuilder` 新建 5 标量（`new()+finish`） | 14.85 M/s | 17.44 M/s | 0.852× |
| `DocBuilder` 新建 7 节点（含 text/array） | 13.71 M/s | 16.63 M/s | 0.824× |
| `DocBuilder` 复用 5 标量 | **28.94 M/s** | 24.30 M/s | **1.191×** |

**根因**

- `DocMut::empty_object` 已有容量预分配（nodes8/keys8/buf32）；但每次 `insert` 执行 `get_node`、`ancestors_of`（返回含 130 项数组布局的 `Ancestors` 枚举）、`validate_value`（递归、`ValueStats`）、`find_key_pos` 线性扫描、limit 检查、`write_value`（递归函数 + `Value` 32B 传值）。即使已内联，分支与枚举/统计仍多于 EiData 的扁平专用 `insert_int/f64/bool/text` 路径。
- 含文本的 7 节点形状：fh_data 需要 `Value::Text(String::to_owned())` 分配并构造 `String`，EiData `insert_text(&str)` 直接向 blob 追加字节；这属于 API/值模型差异，但可通过提供无额外 String 分配的编辑辅助或 `Value` 借用变体优化。
- `DocBuilder` 新建：3 次分配（256 B）比 EiData 4 次（512 B）更省，但每次 `check_can_add` 分支较多、`key` 复制到 aux + `pending_key` 状态管理、`finish` 移动向量；复用路径已反超（1.191×）。
- `DocBuilder::new()` 预分配 nodes8/aux64 与 `begin_object` 预留 keys8 已避免典型增长；微优化空间仍在纯逻辑分支与内联边界。

**优化方案**

- `DocMut`：
  - 为常见标量/字符串编辑提供 `#[inline]` 专用辅助（公共 API 可保留 `impl Into<Value>`，内部走 `Value` 快速匹配），根对象（`object == 0`）跳过 `Ancestors` 计算/枚举构造，直接谓词判断 `object == 0` 并使用 `&[0]` 路径；
  - 增加根对象成员键存在性位图/小型 bloom（类似 EiData `key_mask`，但作为 `DocMut` 内部可选字段，需重新评审 `DocMut` 布局与 `freeze` 兼容性；如增加字段需保持 `freeze` 零分配并同步设计文档）；
  - 对 `Value::Text(String)` 之外，可评估公开 API 增加 `insert_text(&str)`/`insert_bytes(&[u8])` 便捷方法（不改变 `Value` 语义、与 EiData 对齐），避免调用方强制构造 `String`；
  - 预检合并：`validate_value` 对单标量直接返回常量 `ValueStats`，`insert_new_key_checked` 合并 `check_stats_fit` 与 key 长度检查（已有部分）；减少 `Result` 包装与错误分支在热路径的指令数（保持错误路径正确）。
- `DocBuilder`：
  - 精简 `check_can_add` 为热路径单一分支（区分 root/对象/数组状态位），`pending_key` 改用 `(off,len,flags)` 紧凑字段或状态枚举；将 `key()` 的 aux 写入与 `append_node` 合并减少状态切换；
  - 保持 `DocBuilder::new` 预分配策略，并对 `DocBuilder::object()`/`array()` 增加专用根构造路径（若 API 允许，新增 `DocBuilder::object()` 与 `array()` 别名，不破坏现有 `new()`）；
  - 保持/提升复用路径零分配。
- **风险**：任何 `DocMut` 布局变更都会影响 `freeze()` 移动语义、`to_owned/to_mut`、分配计数测试与设计文档；优先做不改变字段的逻辑优化 + 便捷方法，字段级缓存作为独立 ADR 评审。

**验收指标**：`DocMut`/`DocBuilder` 新建达到 EiData 的 ≥0.85×（目标 ≥0.95×），同时改善 PRD 6.2 目标偏差（当前 `DocMut` 构造 11.873、`DocBuilder` 新建 14.339，目标均 ≥15 M/s）；复用保持 ≥1.15×（当前 1.191×）；所有编辑测试、原子性测试、分配测试与 `freeze` 零分配不变。

### 1.6 `NodeView` 大小与遍历迭代（P2）

**证据**

| 操作 | fh_data | EiData | 比值 |
|---|---:|---:|---:|
| 公开 `iter()` 递归遍历 8001 节点 | 495.4 M nodes/s | 865.0 M nodes/s | 0.573× |
| 100k 数组子节点迭代 | 1,422.5 M elems/s | 2,065.3 M elems/s | 0.689× |
| 标量取值 | 0.272 ns | 0.442 ns | **1.626×** |
| 1024 成员索引查找 | 8.09 ns | 9.47 ns | **1.171×** |
| 嵌套指针 `/a/b/0/c` | 15.0 ns | 92.6 ns | **6.176×**（保留优势） |
| 扁平 `iter_nodes()`（fh 独有） | 8,349 M nodes/s | 无公开等价 | — |

**根因**：`NodeView<'d>` 当前持有 `View<'d>`（nodes/keys/primary/aux 四个切片 = 64 B）+ `id: u32` → 72 B；每次 `iter()`/`entries()` 迭代复制 72 B；EiData `NodeRef` 仅 `&Doc` + `u32`（16 B）。

**优化方案（按风险递进）**

1. **低风险**：为遍历提供轻量视图/迭代项（例如内部文档存储收敛后的 `NodeId` 迭代接口），保持现有 `NodeView` API；在文档中标注热路径推荐 `iter_nodes()` 或新轻量 API；为 `Children`/`Entries` 迭代器内联构造并避免重复 `View` 复制（编译器已部分内联，但仍受返回类型大小限制）。
2. **中风险结构重构**：将 `Doc` 的 `keys`/`primary`/`aux` 收敛到单一 `Store` 结构（或把字节存储合并为统一 `BytesStore`），`DocView` 同样借用该 `Store`，从而 `NodeView` 可缩减为 `{ nodes: &[Node], store: &Store, id }`（约 40 B）或 `{ doc_ref: &Doc, id }`（16 B，针对 `Doc` 路径）。评估 `DocMut::as_doc` 的视图生命周期方案（可能需要为 `DocView` 设计无自引用表示），确保零分配访问不退化。
3. **不改格式/不引 `unsafe`**：所有缩减严格保持纯安全 Rust 与生命周期语义；`NodeView` 为 `Copy` 公开类型，不得破坏外部 API 语义。

**验收指标**：递归遍历/子节点迭代达到 EiData ≥0.85×（目标 ≥1.0×），现有 `iter_nodes()` 不退步；`NodeView` 大小记录在 design/bench 中，所有访问方法基准保持 PRD 达标线。

### 1.7 MessagePack 6.3 弱项专项（P1，与前述优化复用）

**证据（`bench/results/latest.json`，基线为 `rmp-serde`/`rmpv`/`zerompk` 三者最优数）**

| 维度 | 现状 | 目标 | 对应优化 |
|---|---:|---:|---|
| 编码吞吐比（语料中位） | 0.935×（达标线 ≥0.90×） | ≥1.00× | §1.4 字典/编码热路径、§1.3 标量快路径 |
| `typical_config` / `repeated_keys` 编码 | 0.843× / 0.645× | 各 ≥0.90× | §1.4 字典哈希/查找缓存与分支布局 |
| `wide_object` 解码吞吐比 | 0.601×（`zerompk` 14.0 µs vs FhBin 23.3 µs） | ≥0.85× | §1.1 宽对象判重、§1.2 容量/内存、§1.6 迭代/解析热路径 |
| `small_doc` 解码延迟加速 | 1.081×（达标线 ≥1.00×，目标 ≥1.20× 未达） | ≥1.20× | 减少解码固定开销（头部/帧栈初始化、键表/重复键快路径）与 §1.2 |
| 其余语料载荷比中位 | 1.011×（达标线 ≤1.05×，目标 ≤1.00× 未达） | 保持 ≤1.05× | **不修改 FhBin v1 格式**；`deep_nested` 2.178×、`numeric_dense` 1.068×、`small_doc` 1.609× 属 v1 取舍 |
| 高重复键载荷比 | 0.270×（小 73.0%） | 保持 | 保持字典压缩与确定性 |

- 小文档解码固定开销：减少 `decode` 入口的固定初始化与通用状态机分支（小对象/小数组快速路径、键表与重复键检查快路径），目标 `small_doc` 单次解码从 81.4 ns 降至 ≤73 ns（相对 `zerompk` 88.0 ns 达到 ≥1.20× 目标）。
- 目标口径仍以多语料中位值与分布共同评估；`small_doc` 解码延迟与 `wide_object` 解码吞吐是单语料弱项，需在 `bench/results/latest.json` 中记录改善幅度并解释剩余差距。
- `deep_nested`/`numeric_dense`/`small_doc` 载荷体积偏大源于已决设计（不引入内联短容器/小整数变体）；若未来业务要求压缩这两类语料，需递增 FhBin 格式版本并另行评审，不属于本轮版本 1 优化范围。

### 1.8 基准门禁与回归体系（P2）

- 固化 `bench/results/eidata_compare.json` 为对标基线（或 `bench/results/eidata_compare_baseline.json`），新增脚本/基准检查：关键指标（FhBin 编解码、DOM 访问、构造）相对基线退化 >5%~8% 阻断；保留历史快照。
- 将 `bench/eidata_compare` 纳入可选 CI/本地脚本（路径依赖 EiData 仓库，CI 环境缺失时明确 skip 并记录原因）；核心 PRD 基准仍使用 `cargo bench` 与 `bench/results/latest.json`。
- 为内存分配新增独立基准输出（分配次数/字节），避免仅看吞吐掩盖内存退化；扩展 `tests/alloc_count.rs` 到字符串密集/宽对象/大规模文档（必要时缩小语料保持测试时间可控）。

## 2. 分阶段实施计划

### 阶段 1（P0，先做 1.1 + 1.2）
1. 在 `tests/` 增加宽对象重复键与分配计数回归测试（先写失败/基线测试）。
2. 实现可复用 `KeySet` 哈希判重替换 `validate_wide_object_keys_unique()` 排序路径；验证 `strings_1m`/`wide_10k` 解码与分配字节。
3. 调整解码容量预估/键表预留策略，跑 `tests/alloc_count.rs` 扩展用例与全量功能/畸形输入测试。
4. 跑 `cargo bench` + `eidata_compare`，对比基线并更新 `docs/BENCHMARK_REPORT.md` 对标数据；如收益达标进入阶段 2。

### 阶段 2（P1，1.3 + 1.4 + 1.5 + 1.7）
1. 标量/整数数组编解码快路径（1.3）与小文档解码固定开销（1.7），确保畸形输入/确定性输出测试覆盖。
2. 编码容器/字典路径优化（1.4），先剖析再改单变量，记录前后数据；同时跟踪 MessagePack 编码中位比与 `typical_config`/`repeated_keys`。
3. 构造热路径优化（1.5），优先逻辑内联与根路径特化/便捷方法；字段级变更另立 ADR。
4. 全量测试矩阵 + clippy/fmt + 分配测试 + `cargo bench` 与 `eidata_compare` 基准对比。

### 阶段 3（P2，1.6 + 1.8）
1. 评估轻量遍历 API 与 `NodeView` 结构重构，先做原型基准与 API 影响评审，再决定是否落地。
2. 固化对标基线与回归门禁，补齐基准/文档同步（README/DESIGN/报告）。

## 3. 优化项验收总表

| 项目 | 验收命令/基准 | 通过标准 |
|---|---|---|
| 全部功能正确性 | `cargo test`、`cargo test --features serde`、`cargo test --no-default-features`、`cargo test --release --features serde` | 全部通过，不弱化/删除/跳过测试 |
| 代码质量 | `cargo fmt --all -- --check`、`cargo clippy --all-targets --all-features -- -D warnings` | 0 警告 |
| PRD 6.2 性能 | `cargo bench` | 全部达标线保持；不出现相对基线明显退化 |
| PRD 6.3 MessagePack 对照 | `cargo bench`（`msgpack_compare`） | 编码中位比 ≥1.00×、解码中位比 ≥1.50×、`wide_object` 解码 ≥0.85×、`small_doc` 解码 ≥1.20×；高重复键/其余载荷达标线保持 |
| EiData 对标 | `bench/eidata_compare` | P0/P1 目标见 §0；所有差异在报告中更新并解释 |
| 分配预算 | `tests/alloc_count.rs`（扩展后） | 典型/字典/宽对象/字符串密集解码分配次数 ≤4；复用/访问 0 分配；分配字节改善达标 |
| 输出确定性 | `tests/fhbin.rs` 往返/确定性/畸形测试 | FhBin version 1 字节输出与优化前一致；畸形输入全部报错不 panic |
| 文档同步 | `docs/BENCHMARK_REPORT.md`、`docs/OPTIMIZATION_PLAN.md`、`docs/DESIGN.md`、`README.md` | 基准数据、API/设计变更、偏差说明同步更新 |

## 4. 非优化项与边界说明

- **不引入 JSON/文本格式解析**：fh_data 的 PRD 明确将 JSON/TOML/YAML 等列为非目标；若业务需要 JSON 生态，应选择 EiData 或通过 serde 外部适配，不为对标扩充范围。
- **不改变 FhBin version 1 语义**：不增加内联小整数/短容器变体，不改变头部/对齐/尾部规则；MessagePack 对照中的载荷体积偏差（`deep_nested` 2.178×、`numeric_dense` 1.068×、`small_doc` 1.609×）是 version 1 设计取舍，如需改善应递增版本并另行评审。
- **不降低安全性/确定性**：热路径优化不得引入 `unsafe`（库保持纯安全）、不得改变错误码/原子性、不得使用随机种子影响输出，不得取消畸形输入校验。
- **深度上限 128 与 no_std**：属于 PRD 既有硬约束/范围，分别维持现状；若未来需求变化需先修订 PRD/设计文档并同步验收标准。

## 5. 参考基线

- 基准测试报告（PRD 6.2/6.3 + EiData 对标）：[docs/BENCHMARK_REPORT.md](BENCHMARK_REPORT.md)
- 原始数据：`bench/results/latest.json`、`bench/results/baseline.json`、`bench/results/eidata_compare.json`、`bench/results/eidata_compare_baseline.json`
- 基准程序：`benches/bench.rs`、`benches/msgpack_compare.rs`、`bench/eidata_compare/`、`bench/check_regression.py`
- FhBin 格式规范：[docs/FHBIN_SPEC.md](FHBIN_SPEC.md)

## 6. 实施结果（2026-12-16）

已按阶段 1–3 落地核心优化项，FhBin version 1 字节输出形态不变（确定性/往返/畸形输入测试全部通过）；最终数据见 [docs/BENCHMARK_REPORT.md](BENCHMARK_REPORT.md)、`bench/results/latest.json`、`bench/results/eidata_compare.json`（对比 `bench/results/eidata_compare_baseline.json`）。

### 6.1 落地内容

- **§1.1 宽对象判重**：`validate.rs` 用可复用开放寻址 `KeySet`（64 位槽打包 `hash32 | node_id`，哈希命中后字节精确比较）替换排序 scratch，解码/严格校验共用；新增宽对象重复键位置与键长度边界测试。
- **§1.2 解码容量/分配**：解码器根据根节点 peeking 与已观测字节/条目比自适应增长表容量（节点表预分配上限提高到 8M 条目，避免大文档二次 realloc），宽对象/根对象按成员数精确预留键表；新增 8000 键宽对象、>1M 节点大文档与小对象分配测试（`tests/alloc_count.rs`）。
- **§1.3 标量快路径**：解码数组连续标量快循环；编码器对标量数组成员/对象标量成员使用直接 tag+varint 快循环；整数写入走 1/2/3 字节分支。
- **§1.4 编码容器/字典路径**：键字典缓存改为短键内联字节比较（`key_bytes_eq`，覆盖空键/1..8/9..16/>16 长度，避免热路径 libc `bcmp` 调用），字典哈希与探测复用；键长度边界字典测试覆盖。
- **§1.5 构造热路径**：`DocMut` 根对象新增标量/字节/空数组 `insert` 快路径（根键 bloom 无碰撞时免线性扫描/递归验证），bloom 哈希简化为单次乘法；`DocBuilder` 栈由 `[OpenFrame;128]` 压缩为 `[NodeId;128]`，打开容器的 `child_count` 直接增量维护在节点低 32 位，去重冗余长度检查并内联字符串/容器写入。
- **§1.6 `NodeView`/遍历**：统一 `Store { nodes, keys, owned, borrowed, aux }`，`NodeView` 缩为 16 B（`&Store` + `id` + 缓存直接子节点数），`DocView`/`Children`/`Entries`/`DocIter` 同步轻量化；迭代器步进对容器子节点使用可预测分支以避免标量数组的依赖链停顿，递归遍历与子节点迭代均达到目标。
- **§1.7 小文档解码**：为小型内联标量根对象增加专用解码快路径（栈上最多 8 成员，嵌套容器安全回退通用路径），落库分配由 2 次/768 B 量级降为 2 次/136 B，`small_doc` 解码延迟加速由 1.081× 提升到 1.600×。
- **§1.8 基准门禁**：新增 `bench/check_regression.py` 检查 PRD 6.2 指标、PRD 6.3 目标及 EiData 关键指标相对基线的退化（绝对与配对比率双重确认），并输出解码分配前后对比；`tests/alloc_count.rs` 覆盖典型/字典/宽对象/字符串密集/>1M 节点与小对象快路径。

### 6.2 验收对照

| 项目 | 目标 | 优化前 | 最终 | 结论 |
|---|---|---:|---:|---|
| `strings_1m` / `wide_10k` 解码比（对 EiData） | ≥0.85× | 0.419× / 0.395× | **0.902× / 0.905×** | 达标 |
| 解码分配字节 `strings_1m` / `wide_10k` | ≤2× 实际节点+键（目标） | 1.43 / 0.64 MB | **0.40 / 0.37 MB** | 大幅下降 |
| `config_1m` / `large_8m` / `large_64m` 编码比 | ≥0.95× | 0.828× / 0.837× / 0.832× | **1.097× / 1.145× / 1.145×** | 达标 |
| `numbers_1m` / `ints_100k` 编解码比 | ≥0.85× | 0.709×~0.956× | **0.947×~1.147×** | 达标 |
| `DocMut` 构造比（small5 / eidata7） | ≥0.85× | 0.710× / 0.654× | **1.077× / 0.914×** | 达标 |
| `DocBuilder` 新建比（small5 / eidata7） | ≥0.85× | 0.852× / 0.824× | **1.009× / 0.942×** | 达标 |
| `DocBuilder` 复用比 | ≥1.15× | 1.191× | **1.569×** | 达标 |
| 递归遍历 / 100k 子节点迭代比 | ≥0.85× | 0.573× / 0.689× | **1.180× / 0.970×** | 达标 |
| MessagePack 编码中位比 / 解码中位比 | ≥1.00× / ≥2.00× | 0.935× / 2.855× | **1.148× / 3.448×** | 达标 |
| MessagePack `wide_object` 解码 / `small_doc` 解码加速 | ≥0.85× / ≥1.20× | 0.601× / 1.081× | **1.409× / 1.600×** | 达标 |
| PRD 6.2 全部达标线/目标 | 全通过 | 构造/解码部分未达目标 | **全部 `pass=true`** | 达标 |
| 分配预算（宽对象、>1M 节点） | 次数 ≤4，字节 ≤2× | 5 次 / 251.7 MB（large64） | **3 次 / 144.6 MB** | 达标 |
| 文档同步 | README/DESIGN/报告/方案 | — | 已同步（NodeView 16 B、Store、快路径、最终数据） | 完成 |

剩余偏差（有明确解释，非阻塞）：`strings_1m`/`wide_10k` 解码仍约 0.90×（宽对象唯一性校验需二次遍历 + 哈希集合初始化/探测）；`small.json` 15 节点解码 0.842×（固定开销）且分配字节 768 B vs 基线 552 B（次数 2 未增）；`numbers_1m`/`strings_1m` 编码约 0.95×；含 `Value::Text(String)` 的 `DocMut` 7 节点构造 0.914×（调用方 `String` 分配，仍 ≥0.85×）；`DocBuilder` 7 节点 0.942×；`deep_nested` 等载荷体积偏差属 FhBin v1 设计取舍，未修改格式。

### 6.3 验证命令与结果

- `cargo test`：65 项通过；`cargo test --features serde`：72 项通过；`cargo test --no-default-features`：65 项通过；`cargo test --release --features serde` 全部通过。
- `cargo clippy --all-targets --all-features -- -D warnings`：0 警告；`cargo fmt --all -- --check`：通过。
- `cargo bench`：PRD 6.2 全部指标 `pass=true`，PRD 6.3 全部目标 `pass=true`。
- EiData 同进程对标：`bench/eidata_compare` 成功运行；`python3 bench/check_regression.py` 通过（仅有未双重确认的噪声警告）。

## 7. 第二轮改进与工程补齐（2026-12-16）

在第一轮基础上，按后续建议逐项完成以下工作（FhBin v1 字节输出保持不变，golden vectors 校验通过）：

1. **宽对象/字符串解码追平并反超（P0）**
   - 新增解码专用宽对象校验路径与确定性 32 位混合哈希；当整个键表恰好属于根宽内联对象（`keys.len() == root_child_count`，覆盖 `strings_1m`/`wide_10k`）时直接对键表哈希判重，跳过节点遍历与键索引间接寻址；朴素/根节点路径保留并覆盖嵌套对象。
   - 宽对象重复键测试扩展到首/中/尾/相邻/首尾、长键、嵌套宽对象与嵌套对象键等路径（`tests/scale.rs`）。
   - 结果：`strings_1m` 解码 **1.206×**、`wide_10k` 解码 **1.156×**（目标 ≥1.00×）。
2. **小文档解码固定开销（P0）**
   - 小根对象解析改为双级栈上快路径：≤64 字节标量根用约 200 B 栈帧极紧凑解析；≤128 字节支持嵌套容器/小宽对象（≤32 节点、深度 ≤16），任何异常安全回退通用解码器；仅在成功时构造精确大小 `Vec`。
   - 结果：`small.json` 解码 **1.214×**（目标 ≥0.95×），分配 2 次 / **328 B**（目标 ≤600 B）；MessagePack `small_doc` 解码加速 **1.516×**、编码 **1.685×**。
3. **编码收尾（P0）**
   - 字典/非字典对象快循环拆分、内联键写入；标量 Dec 合并 9 字节写入；按节点数与字节负载预估输出容量避免 `strings_1m`/`wide_object` 重分配；动态字节复制改分块内联存储 helper（`append_bytes`）。
   - 结果：`strings_1m` 编码 **1.177×**、`numbers_1m` **1.012×**、`ints_100k` **1.027×**、`config/large_*` **1.20×~1.23×**（`wide_10k` 编码 0.995× 处于波动边界）；MessagePack 编码中位比 **1.464×**（目标 ≥1.15×），`wide_object` 编码 **1.196×**（目标 ≥1.00×）。
4. **`DocMut` 借用标量写入 API（P1）**
   - 新增 `insert_text`/`insert_bytes`/`insert_int`/`insert_dec`/`insert_bool`，经 `insert_prepared` 复用根对象快路径与通用 upsert 路径，不构造临时 `Value`/`String`；补充嵌套对象、顺序保持、类型不符原子性及容量足够时零分配测试。
   - 结果：`DocMut` 7 节点含文本构造 **0.929×**（目标 ≥0.85×），5 节点构造/冻结 1.068×/1.056×。
5. **解码分配上界加固（P1）**
   - peek 阶段校验根子节点数不得超过剩余节点流字节数，畸形小输入声明巨大子节点数不再触发超量预分配；`tests/alloc_count.rs` 覆盖畸形数组/对象分配 ≤4 KiB；DESIGN §4.5 记录预分配上界与可配置配额 API 的评估结论（当前不新增公开 API）。
6. **FhBin v2 体积评审（P2）**
   - 新增 [docs/adr/0001-fhbin-v2-format.md](adr/0001-fhbin-v2-format.md)：评估短容器 tag、小整数内联、紧凑头部、短键/短字符串等候选及体积估算（`deep_nested` 233→~130 B、`numeric_dense` 2092→~1980 B、`small_doc` 74→~50 B）；结论为暂缓实施，保持 v1 与 PRD 单一格式约束，待 PRD 允许版本演进后再立项。
7. **测试、文档与门禁补齐（P2）**
   - 新增 `tests/golden.rs`（FhBin v1 内联/字典 golden 字节向量）、`tests/fuzz_smoke.rs`（确定性随机字节/变异/结构化畸形）、嵌套小对象分配与深嵌套回退测试；
   - 新增 [docs/ERROR_CODES.md](ERROR_CODES.md)、[docs/adr/README.md](adr/README.md)、[`examples/basic.rs`](../examples/basic.rs) 与 CI `.github/workflows/ci.yml`（fmt/clippy/examples/feature 矩阵/基准门禁；无外部 EiData 仓库时显式跳过并记录原因）；
   - `bench/check_regression.py` 支持 `--skip-eidata` 与缺失制品自动跳过，`bench/README.md`、README、DESIGN、本方案与基准报告同步最终数据。
8. **最终验收摘要**
   - PRD 6.2 全部达标线与目标通过（编码 3.82 GB/s、解码 256.3 M nodes/s、构造 17.0/17.3/35.5 M/s）；
   - PRD 6.3 全部目标通过（编码中位 1.464×、解码中位 3.291×、`small_doc` 1.685×/1.516×）；
   - EiData：`strings_1m`/`wide_10k`/`small` 解码 1.21×/1.16×/1.21×，`strings`/`numbers`/`ints`/`config`/`large_*` 编码 1.01×~1.23×，构造/遍历均 ≥0.85×；剩余 `wide_10k` 编码 0.995× 与 `large_8m`/`large_64m` 解码约 0.98×/0.99× 处于波动边界并已记录；
   - 全量测试矩阵、clippy、fmt、golden、fuzz smoke、分配测试与回归门禁通过（见最终提交说明/CI）。

## 8. 独立代码审查修正（2026-12-16）

合并前对分支执行独立审查，修复以下问题并补充回归测试：

1. **严格校验/`to_mut`/serde 复用表残留**：`validate.rs` 的 `KeySet::reset` 在表扩容时未清除旧槽位，导致「多个宽对象共用某键且第二个对象扩大表」的合法文档被误判 `DuplicateKey`。已改为增长时清除旧区域并保证新槽位初始化；新增 `tests/scale.rs::ac09_multiple_wide_objects_key_uniqueness` 覆盖 `validate_strict`、`encode/decode`、`to_mut`。
2. **长键哈希漏字节**：`fast_key_hash32` 对 `8k+r` 长度键曾跳过长键尾部前的中间字节，构造碰撞可退化为 O(m²) 线性探测。已改为按 8 字节分块覆盖全部字节并混合尾块；新增哈希单元测试 `fast_hash_covers_gap_bytes` 与集成测试 `ac09_wide_keys_with_middle_gap_bytes`。
3. **嵌套宽对象分配预算**：解码器通用宽对象校验原为每个对象分配独立槽位表，且小对象密集根数组初值偏小导致分配次数 5–6 次。已改为整文档复用同一槽位缓冲，并对 ≤4 KiB 节点流用键表上界 `node_len/2+8`、节点表 `node_len/8+8` 估算初始容量；`tests/alloc_count.rs` 新增嵌套双宽对象 ≤4 次分配测试。
4. **混合借出源编码容量**：`encode_new` 在 `aux` 非空时只按 `aux` 估算，忽略借出源中大量数据导致输出缓冲重复增长。已改为混合缓冲时统计存活文本/字节与键字节总量；`tests/alloc_count.rs` 新增 100 KB 源 + 小借出文本编码分配 ≤2 KiB 测试。
5. **文档同步**：DESIGN/README/基准报告/方案更新上述预算与实测数据；`tests/golden.rs` 与 v1 确定性测试确认编码字节未变。

最终复核：全量默认/`serde`/`--no-default-features`/release+serde 测试（76/83/76/83 项）通过，clippy/fmt 通过，`cargo bench` 与 EiData 对标门禁通过。

## 9. 升级路线第 1～5 项实施结果（2026-12-16，FhBin v2 唯一格式）

按后续升级建议完成第 1～5 项（不含 no_std/深度512 扩展）：

1. **基线发布与交付**：合并 PR #1 并切换 GitHub 默认分支为 `main`；打 tag `v0.1.0` 并创建 Release，冻结 FhBin v1 规范/golden/基准基线；新增 `bench/run_bench_gate.sh`、`bench/run_eidata_compare_median.py`（3 次完整 harness 中位数）与 `.github/workflows/bench.yml` 自托管 benchmark runner 门禁。
2. **性能收尾**：
   - FhBin v2 解码热路径内联 varint/zigzag、数组标量内联解析、FixInt/短 tag 快速拆包，PRD 解码 **270.4 M nodes/s**（目标≥250）；EiData 3-run median：`large_8m`/`large_64m` 解码 **1.203× / 1.073×**（目标≥1.0）、`strings_1m`/`wide_10k` 编码 **1.167× / 1.149×**（目标≥1.05）。
   - 输出缓冲容量预估、字典/非字典对象循环拆分、短字节分块复制 helper 与内联键直接写出（`wide_10k` 编码 0.99×→1.15×）。
   - 稳定采样：首次引入 3-run median 汇总脚本，替代单次运行作为对标报告口径。
3. **内存与安全升级**：
   - 解码表估算系数调整为 `node_len/64+8`、宽根对象键表直查校验表改为按 1.5× 精确容量（非 2 次幂），`strings_1m` 解码分配 402 KB → **288 KB（-28%）**，`wide_10k` 371 KB → **360 KB**；小/嵌套文档容量估算保留 ≤4 次分配。
   - 新增公开 `DecodeLimits { max_nodes, max_keys, max_alloc_bytes }`、`decode_with_limits`/`decode_owned_with_limits`（默认不限制、无限制路径零额外检查），超限返回 `LimitExceeded`；新增 [ADR 0002](adr/0002-decode-limits.md) 与 `tests/limits.rs`。
   - 新增 `fuzz/` cargo-fuzz 目标与 v2 种子语料、`.github/workflows/nightly.yml`（Miri + fuzz）。
4. **FhBin v2 唯一样式升级（v1 移除、不考虑兼容）**：
   - 采纳并实施 [ADR 0001](adr/0001-fhbin-v2-format.md)：紧凑头部（10/14/18B）、FixInt `0x49..=0xE8`、短 Text/Bin/Array/Object + 长形式 canonical 拒绝、`0x03` 非规范值拒绝；v1 版本返回 `UnsupportedVersion`。同步重写 [FHBIN_SPEC.md](FHBIN_SPEC.md)、PRD（v2.2）、DESIGN、CLAUDE、ERROR_CODES 与 v2 golden 向量。
   - 体积：`deep_nested` 233→117 B（载荷比 2.178→1.093）、`numeric_dense` 2092→2020 B（1.068→1.032）、`small_doc` 74→56 B（1.609→1.217）、`repeated_keys` 6631→5829 B（0.238×）；EiData `small` 147→123 B、`config_1m` 565→513 KB、`large_*` 约 -11%。
5. **构造与 API 体验**：
   - 新增 `DocMut::set_text/set_bytes/set_int/set_dec/set_bool` 与 `set_path_text/set_path_bytes/set_path_int/set_path_dec/set_path_bool` 借用替换 API；`insert`/`set`/`set_path` 标量值委托统一 `insert_prepared`/`set_prepared` 内核并保持零分配热路径。
   - 基准新增 `docmut_eidata7_borrowed`（借用 helper API 7 节点含文本）：构造+freeze 达到 EiData **1.323×**（原 `Value::Text(String)` 形态 0.91×）；新增 [docs/COOKBOOK.md](COOKBOOK.md) 场景指南与示例更新。

### 最终验收

- `cargo test`：80 passed；`--features serde`：87 passed；`--no-default-features`：80 passed；`--release --features serde` 全部通过；fuzz crate `cargo check` 通过。
- `cargo fmt --all -- --check`、`cargo clippy --all-targets --all-features -- -D warnings`：通过。
- `cargo bench`：PRD 6.2 全部达标线与目标通过；PRD 6.3 全部目标通过（编码中位 1.302×、解码 3.846×、small_doc 1.528×/1.710×、载荷比中位 1.004、重复键 0.238×）。
- `python3 bench/run_eidata_compare_median.py 3` + `python3 bench/check_regression.py`：通过；残余 `ints_100k` 编码 0.881× 与小数组访问 0.906× 已记录为后续可选优化点。


## 10. 0.2.0 发布后残余性能项优化（ints_100k 编码 / 小数组随机访问）

在 0.2.0 发布后对两项既有 EiData 对标残余项做定向微调（均保持纯安全 Rust、输出字节不变）：

1. **基线**（`bench/results/eidata_compare.json` 既有提交值与本次改动前 3-run median）：
   - `ints_100k` FhBin 编码：既有比值 **0.881×**（fh 208.7 µs vs EiData 182.9 µs）；改动前同机复测 1.025×（fh 193.0 µs vs EiData 197.5 µs，存在机器波动）。
   - 小数组随机访问（i≤8）：既有比值 **0.906×**（fh 1.783 ns vs EiData 1.522 ns）；改动前同机复测 0.902×（fh 1.735 ns vs EiData 1.565 ns）。
2. **改动与归因**：
   - `src/fhbin/encode.rs` 数组标量快速路径由逐子节点下标/边界循环改为 `src_nodes[crel..].iter().take(remaining)` 切片迭代，消除每次子节点的重复边界检查与 `rel` 算术；`should_use_dict` 在 `view.keys.is_empty()` 时直接返回，无键数组跳过对 10 万节点的字典采样扫描。
   - `src/doc.rs` `Store::get_index` / `NodeView::get_index` 使用 `usize` 下标与 `#[inline(always)]`，标量节点步长分支避免 `checked_add`，容器子树跳转保留溢出检查（返回 `None` 不 panic）。
   - 尝试过的负收益方案：整数写出改为 `extend_from_slice` 小数组（`ints_100k` 336 µs，显著退化）已回退；保留多次 `push` 实现。
3. **改动后**（3-run median，`bench/results/eidata_compare.json` 与 `bench/results/latest.json`）：
   - `ints_100k` 编码：**1.209×**（fh 161.6 µs vs EiData 195.3 µs）；解码维持 1.796×；FhBin 格式与 golden 向量不变，`tests/fhbin.rs`/`tests/golden.rs` 全通过。
   - 小数组随机访问：EiData 比值 **1.042×**（fh 1.631 ns vs EiData 1.608 ns）；核心门禁 `small_array_random_access_ns` 1.825 → **1.604 ns**。
   - PRD 6.2 / 6.3 回归门禁通过；核心 `encode 3.476 GB/s / decode 268.7 M nodes/s`（仍高于达标线与目标，受单机测量波动影响）。
4. **复现**：`cargo bench`；`cargo bench --no-default-features --bench bench --bench msgpack_compare`；`python3 bench/run_eidata_compare_median.py 3`；`python3 bench/check_regression.py`。
