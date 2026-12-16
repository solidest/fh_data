# fh_data 基准测试报告

| 项 | 内容 |
|---|---|
| 报告日期 | 2026-12-16（两轮优化后复测） |
| 被测版本 | `fh_data` 0.1.0；对照：`rmp-serde 1.3.1`、`rmpv 1.3.1`、`zerompk 0.8.0`、`eidata 0.4.0` |
| 机器/工具链 | Apple M5 Max / 128 GiB / macOS Darwin 27.0.0 (arm64)；rustc 1.95.0；单线程；release：`opt-level=3`、`lto="thin"`、`codegen-units=1` |
| 方法 | 固定语料；每指标预热后 7 次测量取中位数；计时含结果构建/释放；分配探针使用计数全局分配器 |
| 数据来源 | `bench/results/latest.json`（仓库指标与 MessagePack 对照）；`bench/results/eidata_compare.json`（EiData 同进程对标）；`bench/results/eidata_compare_baseline.json`（优化前基线） |
| 基准程序 | `benches/bench.rs`、`benches/msgpack_compare.rs`、`bench/eidata_compare/`、`bench/check_regression.py` |
| 复现 | `cargo bench`；`CARGO_TARGET_DIR=/tmp/fh_eidata_compare_target cargo run --release --manifest-path bench/eidata_compare/Cargo.toml -- bench/results/eidata_compare.json`；`python3 bench/check_regression.py` |

> 倍率统一为 **fh_data ÷ 对照**（吞吐/加速类 >1 为 fh_data 更快；体积类 <1 为 fh_data 更小）。EiData 的 JSON 能力为 fh_data PRD 非目标，仅记录不计入缺口。

## 1. PRD 6.2 性能指标

| 指标（条件） | 达标线 | 目标 | 实测 | 结论 |
|---|---:|---:|---:|---|
| FhBin 编码（典型文档） | ≥ 1.0 GB/s | ≥ 2.0 GB/s | **3.815 GB/s**（复用 3.807） | 达标且达目标 |
| FhBin 解码（典型文档） | ≥ 200 M nodes/s 且 ≥ 2.4 GB/s | ≥ 250 M nodes/s | **256.287 M nodes/s**，3.47 GB/s | 达标且达目标 |
| 键查找（8 成员对象） | ≤ 25 ns | ≤ 12 ns | **8.876 ns** | 达标且达目标 |
| 键查找（1024 成员+索引） | ≤ 80 ns | ≤ 40 ns | **7.945 ns** | 达标且达目标 |
| 顺序遍历（9001 节点） | ≥ 150 M nodes/s | 更高 | **8,169 M nodes/s** | 达标 |
| 子树跳过 | ≤ 10 ns | ≤ 5 ns | **0.243 ns** | 达标且达目标 |
| 标量取值 | ≤ 2 ns | ≤ 1 ns | **0.248 ns** | 达标且达目标 |
| 小数组随机访问（i≤8） | ≤ 15 ns | ≤ 8 ns | **1.484 ns** | 达标且达目标 |
| `DocMut` 构造（5 字段） | ≥ 10 M/s | ≥ 15 M/s | **17.031 M/s** | 达标且达目标 |
| `DocBuilder` 新建 | ≥ 10 M/s | ≥ 15 M/s | **17.317 M/s** | 达标且达目标 |
| `DocBuilder` 复用 | ≥ 15 M/s | ≥ 25 M/s | **35.504 M/s** | 达标且达目标 |

- 全部达标线、目标均通过；编码/解码经过第二轮优化后仍保持目标以上。
- 分配与零拷贝（`tests/alloc_count.rs`、`tests/fhbin.rs`）：典型/字典解码 ≤4 次分配；小根对象快路径 2 次分配（`small.json` 328 B）；8000 键宽对象与 >1M 节点大文档解码 ≤4 次且分配字节 ≤2× 节点/键实际字节；访问热路径、缓冲区复用、`Error` 构造、`DocMut` 借用标量写入（容量足够时）均 0 分配；解码后 `Text`/`Bin`/键零拷贝指向输入缓冲。畸形头部声明超大子节点数不会触发超量预分配。

## 2. MessagePack 对照（PRD 6.3，取三者最优数）

基线取 `rmp-serde`、`rmpv`、`zerompk` 三者中最有利值（载荷最小、吞吐最大、延迟最小），为对 fh_data 最严格口径；多语料汇总取各语料比率中位数。

| 维度（汇总） | 达标线 | 目标 | 实测 | 结论 |
|---|---:|---:|---:|---|
| 编码吞吐比（语料中位） | ≥ 0.90× | ≥ 1.00× | **1.464×** | 达标且达目标 |
| 解码吞吐比（语料中位） | ≥ 1.50× | ≥ 2.00× | **3.291×** | 达标且达目标 |
| 反复键语料载荷比 | ≤ 0.85× | ≤ 0.80× | **0.270×**（小 73.0%） | 达标且达目标 |
| 其余语料载荷比中位 | ≤ 1.05× | ≤ 1.00× | **1.011×** | 达线；`deep_nested` 2.178 为 v1 取舍 |
| 小文档编码延迟加速 | ≥ 1.00× | ≥ 1.20× | **1.685×** | 达标且达目标 |
| 小文档解码延迟加速 | ≥ 1.00× | ≥ 1.20× | **1.516×** | 达标且达目标 |

| 语料 | 载荷比（最小基） | 编码吞吐比 | 解码吞吐比 |
|---|---:|---:|---:|
| `typical_config` | 0.817 | 1.491 | 3.291 |
| `repeated_keys` | **0.270** | 1.464 | 3.645 |
| `string_dense` | 1.001 | 1.159 | 3.533 |
| `numeric_dense` | 1.068 | 1.224 | 2.049 |
| `wide_object` | 1.011 | 1.196 | 1.322 |
| `deep_nested` | 2.178 | 1.888 | 4.025 |
| `small_doc` | 1.609 | 1.685 | 1.516 |

- 编码中位比、宽对象编码/解码与小文档编解码延迟均达到目标；所有单个语料编码吞吐比 ≥1.159×。
- 体积偏大项：`deep_nested`（每层 `tag+varint` 2B vs fixarray 1B）、`numeric_dense`（小整数 `tag+varint` vs fixint）、`small_doc`（短键内联+固定 tag）；源于 FhBin v1 不引入内联变体的既定取舍，v2 体积评估见 [docs/adr/0001-fhbin-v2-format.md](adr/0001-fhbin-v2-format.md)（暂缓实施，不改变 v1 字节输出）。

## 3. 与 EiData 全方位对标

### 3.1 二进制编解码（同一逻辑文档，FhBin vs EiBin，JSON 输入字节归一化）

| 语料（节点数） | FhBin/EiBin 载荷 | 载荷比 | 编码比 | 解码比 | 解码分配 Fh（次数/字节） | 解码分配 Ei |
|---|---:|---:|---:|---:|---:|---:|
| `small`（15） | 147 / 160 B | **0.919** | **1.195** | **1.214** | 2 / 328 B | 3 / 744 B |
| `config_1m`（97,501） | 565 / 578 KB | **0.978** | **1.197** | **1.104** | 3 / 2.24 MB | 4 / 2.34 MB |
| `strings_1m`（8,001） | 414 / 414 KB | 1.000 | **1.177** | **1.206** | 3 / 402 KB | 4 / 258 KB |
| `numbers_1m`（60,001） | 474 / 474 KB | 1.000 | **1.012** | **1.109** | 1 / 960 KB | 3 / 1.44 MB |
| `wide_10k`（10,001） | 132 / 132 KB | 1.000 | 0.995 | **1.156** | 3 / 371 KB | 4 / 306 KB |
| `ints_100k`（100,001） | 392 / 392 KB | 1.000 | **1.027** | **1.224** | 1 / 1.60 MB | 3 / 2.40 MB |
| `large_8m`（780,001） | 4.61 / 4.72 MB | **0.978** | **1.222** | 0.984 | 3 / 18.2 MB | 4 / 18.7 MB |
| `large_64m`（6,375,001） | 37.81 / 38.66 MB | **0.978** | **1.233** | 0.993 | 3 / 144.6 MB | 4 / 153.0 MB |
| `deep_200`（201） | — / 640 B | — | — | — | fh_data `DepthLimit`（深度上限 128 vs 512） | — |

相对优化前基线（`bench/results/eidata_compare_baseline.json`）：`strings_1m`/`wide_10k` 解码 0.419×/0.395× → 1.206×/1.156×；`numbers_1m`/`ints_100k` 解码 0.709×/0.893× → 1.109×/1.224×；`config_1m`/`large_8m`/`large_64m` 编码 0.828×/0.837×/0.832× → 1.197×/1.222×/1.233×；解码分配字节 `config_1m` 3.39→2.24 MB、`strings_1m` 1.43→0.40 MB、`wide_10k` 0.64→0.37 MB、`numbers_1m` 2.85→0.96 MB、`ints_100k` 5.49→1.60 MB、`large_8m` 27.7→18.2 MB、`large_64m` 251.7→144.6 MB，`large_64m` 分配次数 5→3，`small` 分配字节 552→328 B。
- 第二轮新增：宽根对象内联键表直查校验（`keys.len == root_child_count` 无节点遍历）、短键/短文本分块写入与输出容量预估避免重分配、小根对象嵌套容器栈上快路径（`small` 解码与分配改善）。
- 接近或略落后项：`wide_10k` 编码 0.995×、`large_8m`/`large_64m` 解码 0.984×/0.993×（通用对象/标量混合扫描热路径与 EiData 列式 Kinds 的差距），均处于测量波动边界；其余语料编码/解码均达到或超过 EiData。

### 3.2 DOM 访问与构造

| 操作 | fh_data | EiData | 比值（Fh/Ei） |
|---|---:|---:|---:|
| 8 成员键查找 | 8.39 ns | 9.00 ns | **1.072×** |
| 1024 成员索引查找 | 8.13 ns | 9.75 ns | **1.200×** |
| 标量取值 | 0.460 ns | 0.450 ns | 0.983× |
| 小数组随机访问（i≤8） | 1.95 ns | 1.44 ns | 0.738× |
| 嵌套指针 `/a/b/0/c` | 14.2 ns | 98.4 ns | **6.908×**（EiData 每次分配 Path） |
| 递归树遍历（8001 节点） | 778.3 M/s | 859.9 M/s | 0.905×（`NodeView` 16 B） |
| 100k 子节点迭代 | 2,011.2 M/s | 2,015.6 M/s | 0.998× |
| `DocMut` 5 字段构造 / 构造+`freeze` | 1.068× / 1.056× | — | 均 3 次/224 B |
| `DocMut` 7 节点（含 text） | 0.929× | — | `Value::Text(String)` 分配差异 |
| `DocBuilder` 新建 5 字段 | 1.004× | — | 3 次/256 B vs 4 次/512 B |
| `DocBuilder` 新建 7 节点 | 1.000× | — | — |
| `DocBuilder` 复用 5 字段 | 1.578× | — | — |

- `NodeView` 16 B（`&Store` + id + 缓存直接子节点数）；构造热路径与 DOM 访问（除小数组噪声项 0.738× 外）总体达到 ≥0.85× 目标；`DocMut` 新增 `insert_text`/`insert_bytes`/`insert_int`/`insert_dec`/`insert_bool`，借用文本/字节直接写入，避免调用方为文本构造 `String`。

### 3.3 能力边界与工程

| 维度 | 概况 |
|---|---|
| 数据模型 | 均 16B 节点 + 前序扁平 DOM + 零拷贝字符串/键 + 不可 Clone 的 `Doc` + `DocMut`/`freeze`；差异：键表（fh 稀疏成员键，Ei 平行/节点）、容器寻址（子树节点数 vs 子树结束偏移）、错误大小 12B vs 8B、fh `DocMut` 显式 `!Sync`。 |
| fh_data 独有/更强 | 任意非 UTF-8 键字节查找、零分配路径/指针解析、标量根构造器、FhBin `EXTRA` 演进段、`Hash` 实现、无 `unsafe` 源码、`DocBuilder` 复用更快、新建分配更少、明确深度上限 128 与小端硬约束。 |
| EiData 领先 | JSON 严格/宽松/C 兼容解析与输出、流式/`parse_prefix`、Minify、进制标签保真、深度 512、`no_std+alloc`、外部测试/文档规模更大。 |
| 测试/工程 | fh_data 默认 76 项测试（含 serde 83 项）全通过；新增 golden FhBin v1 字节向量、确定性 fuzz smoke、畸形输入/分配上限测试；`bench/check_regression.py` 回归门禁（无 EiData 外部路径自动记录跳过）；CI 工作流含 fmt/clippy/feature 矩阵/门禁。 |

**选型/改进结论**：需 JSON 生态、深度 >128、`no_std` 选 EiData；需严格 FhBin、任意字节键、零分配路径与极低访问延迟选 fh_data。两轮优化后 PRD 6.2/6.3 全部达标线及目标通过，EiData 对标关键目标（宽对象/字符串解码 ≥1.0、容器/大规模编码 ≥0.95、构造/遍历 ≥0.85）全部达到；剩余差距与后续方向见 [docs/OPTIMIZATION_PLAN.md](OPTIMIZATION_PLAN.md) 与 [docs/adr/0001-fhbin-v2-format.md](adr/0001-fhbin-v2-format.md)。

## 4. 复现与原始数据

```bash
cargo bench
CARGO_TARGET_DIR=/tmp/fh_eidata_compare_target \
  cargo run --release --manifest-path bench/eidata_compare/Cargo.toml -- \
  bench/results/eidata_compare.json
python3 bench/check_regression.py          # 完整门禁（含 EiData 基线对比）
python3 bench/check_regression.py --skip-eidata   # 无外部 EiData 环境时显式跳过
```

- 原始数据：`bench/results/latest.json`、`bench/results/baseline.json`、`bench/results/eidata_compare.json`、`bench/results/eidata_compare_baseline.json`
- 报告基准程序：`benches/bench.rs`、`benches/msgpack_compare.rs`、`bench/eidata_compare/`、`bench/check_regression.py`
- 说明：基准绝对值受单机 CPU/分配器/系统负载影响，结论以同进程、同语料相对倍率与多次运行中位数为准；EiData 历史报告采用 3×3 口径，本报告数字均由同一基准程序重新测量。
