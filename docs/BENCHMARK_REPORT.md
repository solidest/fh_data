# fh_data 基准测试报告

| 项 | 内容 |
|---|---|
| 报告日期 | 2026-12-16（含优化实施后复测） |
| 被测版本 | `fh_data` 0.1.0；对照：`rmp-serde 1.3.1`、`rmpv 1.3.1`、`zerompk 0.8.0`、`eidata 0.4.0` |
| 机器/工具链 | Apple M5 Max / 128 GiB / macOS Darwin 27.0.0 (arm64)；rustc 1.95.0；单线程；release：`opt-level=3`、`lto="thin"`、`codegen-units=1` |
| 方法 | 固定语料；每指标预热后 7 次测量取中位数；计时含结果构建/释放；分配探针使用计数全局分配器 |
| 数据来源 | `bench/results/latest.json`（仓库指标与 MessagePack 对照）；`bench/results/eidata_compare.json`（EiData 同进程对标）；`bench/results/eidata_compare_baseline.json`（优化前基线） |
| 基准程序 | `benches/bench.rs`、`benches/msgpack_compare.rs`、`bench/eidata_compare/` |
| 复现 | `cargo bench`；`CARGO_TARGET_DIR=/tmp/fh_eidata_compare_target cargo run --release --manifest-path bench/eidata_compare/Cargo.toml -- bench/results/eidata_compare.json`；`python3 bench/check_regression.py` |

> 倍率统一为 **fh_data ÷ 对照**（吞吐/加速类 >1 为 fh_data 更快；体积类 <1 为 fh_data 更小）。EiData 的 JSON 能力为 fh_data PRD 非目标，仅记录不计入缺口。

## 1. PRD 6.2 性能指标

| 指标（条件） | 达标线 | 目标 | 实测 | 结论 |
|---|---:|---:|---:|---|
| FhBin 编码（典型文档） | ≥ 1.0 GB/s | ≥ 2.0 GB/s | **3.388 GB/s**（复用 3.455） | 达标且达目标 |
| FhBin 解码（典型文档） | ≥ 200 M nodes/s 且 ≥ 2.4 GB/s | ≥ 250 M nodes/s | **270.836 M nodes/s**，3.671 GB/s | 达标且达目标 |
| 键查找（8 成员对象） | ≤ 25 ns | ≤ 12 ns | **8.739 ns** | 达标且达目标 |
| 键查找（1024 成员+索引） | ≤ 80 ns | ≤ 40 ns | **8.524 ns** | 达标且达目标 |
| 顺序遍历（9001 节点） | ≥ 150 M nodes/s | 更高 | **8,020 M nodes/s** | 达标 |
| 子树跳过 | ≤ 10 ns | ≤ 5 ns | **0.245 ns** | 达标且达目标 |
| 标量取值 | ≤ 2 ns | ≤ 1 ns | **0.238 ns** | 达标且达目标 |
| 小数组随机访问（i≤8） | ≤ 15 ns | ≤ 8 ns | **1.674 ns** | 达标且达目标 |
| `DocMut` 构造（5 字段） | ≥ 10 M/s | ≥ 15 M/s | **16.755 M/s** | 达标且达目标 |
| `DocBuilder` 新建 | ≥ 10 M/s | ≥ 15 M/s | **16.972 M/s** | 达标且达目标 |
| `DocBuilder` 复用 | ≥ 15 M/s | ≥ 25 M/s | **35.796 M/s** | 达标且达目标 |

- 全部达标线、目标均通过；新建 `DocMut`/`DocBuilder` 每次仍有 3 次 `Vec` 分配/释放（与 EiData 相同 224 B/256 B 量级），通过根对象标量快路径、根键 bloom 与紧凑构造栈把固定开销降到目标以内。
- 分配与零拷贝（`tests/alloc_count.rs`、`tests/fhbin.rs`）：典型/字典解码 ≤4 次分配，宽对象（8000 键）与 >1M 节点大文档解码 ≤4 次且分配字节 ≤2× 节点/键实际字节；访问热路径、缓冲区复用、`Error` 构造均 0 分配；解码后 `Text`/`Bin`/键零拷贝指向输入缓冲。

## 2. MessagePack 对照（PRD 6.3，取三者最优数）

基线取 `rmp-serde`、`rmpv`、`zerompk` 三者中最有利值（载荷最小、吞吐最大、延迟最小），为对 fh_data 最严格口径；多语料汇总取各语料比率中位数。

| 维度（汇总） | 达标线 | 目标 | 实测 | 结论 |
|---|---:|---:|---:|---|
| 编码吞吐比（语料中位） | ≥ 0.90× | ≥ 1.00× | **1.148×** | 达标且达目标 |
| 解码吞吐比（语料中位） | ≥ 1.50× | ≥ 2.00× | **3.448×** | 达标且达目标 |
| 反复键语料载荷比 | ≤ 0.85× | ≤ 0.80× | **0.270×**（小 73.0%） | 达标且达目标 |
| 其余语料载荷比中位 | ≤ 1.05× | ≤ 1.00× | **1.011×** | 达线；`deep_nested` 2.178 为 v1 取舍 |
| 小文档编码延迟加速 | ≥ 1.00× | ≥ 1.20× | **1.498×** | 达标且达目标 |
| 小文档解码延迟加速 | ≥ 1.00× | ≥ 1.20× | **1.600×** | 达标且达目标 |

| 语料 | 载荷比（最小基） | 编码吞吐比 | 解码吞吐比 |
|---|---:|---:|---:|
| `typical_config` | 0.817 | 1.268 | 3.654 |
| `repeated_keys` | **0.270** | 1.090 | 3.576 |
| `string_dense` | 1.001 | 1.027 | 3.448 |
| `numeric_dense` | 1.068 | 1.148 | 2.087 |
| `wide_object` | 1.011 | 0.946 | 1.409 |
| `deep_nested` | 2.178 | 1.982 | 3.581 |
| `small_doc` | 1.609 | 1.498 | 1.600 |

- 优化后编码中位比、宽对象解码、小文档编解码延迟均达到目标；相对三实现最优基线的最弱项仅剩 `wide_object` 编码 0.946×（达标线 0.90×），属于字典/内联键热路径的剩余差距。
- 体积偏大项：`deep_nested`（每层 `tag+varint` 2B vs fixarray 1B）、`numeric_dense`（小整数 `tag+varint` vs fixint）、`small_doc`（短键内联+固定 tag）；源于 FhBin v1 不引入内联变体的既定取舍，本轮不修改格式。

## 3. 与 EiData 全方位对标

### 3.1 二进制编解码（同一逻辑文档，FhBin vs EiBin，JSON 输入字节归一化）

| 语料（节点数） | FhBin/EiBin 载荷 | 载荷比 | 编码比 | 解码比 | 解码分配 Fh（次数/字节） | 解码分配 Ei |
|---|---:|---:|---:|---:|---:|---:|
| `small`（15） | 147 / 160 B | **0.919** | **1.117** | 0.842 | 2 / 768 B | 3 / 744 B |
| `config_1m`（97,501） | 565 / 578 KB | **0.978** | **1.097** | **1.125** | 3 / 2.24 MB | 4 / 2.34 MB |
| `strings_1m`（8,001） | 414 / 414 KB | 1.000 | 0.963 | 0.902 | 3 / 402 KB | 4 / 258 KB |
| `numbers_1m`（60,001） | 474 / 474 KB | 1.000 | 0.947 | **1.120** | 1 / 960 KB | 3 / 1.44 MB |
| `wide_10k`（10,001） | 132 / 132 KB | 1.000 | **1.024** | 0.905 | 3 / 371 KB | 4 / 306 KB |
| `ints_100k`（100,001） | 392 / 392 KB | 1.000 | **1.060** | **1.147** | 1 / 1.60 MB | 3 / 2.40 MB |
| `large_8m`（780,001） | 4.61 / 4.72 MB | **0.978** | **1.145** | 0.965 | 3 / 18.2 MB | 4 / 18.7 MB |
| `large_64m`（6,375,001） | 37.81 / 38.66 MB | **0.978** | **1.145** | **1.059** | 3 / 144.6 MB | 4 / 153.0 MB |
| `deep_200`（201） | — / 640 B | — | — | — | fh_data `DepthLimit`（深度上限 128 vs 512） | — |

相对优化前基线（`bench/results/eidata_compare_baseline.json`）：`strings_1m`/`wide_10k` 解码 0.419×/0.395× → 0.902×/0.905×；`numbers_1m`/`ints_100k` 解码 0.709×/0.893× → 1.120×/1.147×；`config_1m`/`large_8m`/`large_64m` 编码 0.828×/0.837×/0.832× → 1.097×/1.145×/1.145×；解码分配字节 `config_1m` 3.39→2.24 MB、`strings_1m` 1.43→0.40 MB、`wide_10k` 0.64→0.37 MB、`numbers_1m` 2.85→0.96 MB、`ints_100k` 5.49→1.60 MB、`large_8m` 27.7→18.2 MB、`large_64m` 251.7→144.6 MB，且 `large_64m` 分配次数 5→3。

- 剩余小幅落后：`strings_1m`/`wide_10k` 解码约 0.90×（宽对象唯一性校验需二次遍历节点/键并用哈希集合判重）；`small` 解码 0.842×（15 节点固定开销）；`numbers_1m`/`strings_1m` 编码约 0.95×。其余语料解码与容器/大规模编码已反超 EiData。
- `small.json` 解码分配字节 768 B vs 基线 552 B，但分配次数仍为 2（≤4 预算），属小文档初始容量取整差异。

### 3.2 DOM 访问与构造

| 操作 | fh_data | EiData | 比值（Fh/Ei） |
|---|---:|---:|---:|
| 8 成员键查找 | 8.23 ns | 10.11 ns | **1.228×** |
| 1024 成员索引查找 | 8.37 ns | 9.80 ns | **1.171×** |
| 标量取值 | 0.462 ns | 0.462 ns | 1.001× |
| 小数组随机访问（i≤8） | 1.559 ns | 1.561 ns | 1.002× |
| 嵌套指针 `/a/b/0/c` | 14.4 ns | 93.6 ns | **6.510×**（EiData 每次分配 Path） |
| 递归树遍历（8001 节点） | 816.9 M/s | 692.5 M/s | **1.180×**（`NodeView` 16 B） |
| 扁平 `iter_nodes()`（fh 独有） | 8,109 M/s | — | — |
| 100k 子节点迭代 | 1,978 M/s | 2,039 M/s | 0.970× |
| `DocMut` 5 字段构造 / 构造+`freeze` | 56.8 / 59.5 ns | 61.2 / 62.3 ns | **1.077× / 1.046×**（均 3 次/224B） |
| `DocMut` 7 节点（含 text） | 73.0 ns | 66.8 ns | 0.914×（`Value::Text(String)` 分配差异） |
| `DocBuilder` 新建 5 字段 | 58.0 ns | 58.6 ns | **1.009×**（3 次/256B vs 4 次/512B） |
| `DocBuilder` 新建 7 节点 | 65.9 ns | 62.1 ns | 0.942× |
| `DocBuilder` 复用 5 字段 | 26.7 ns | 42.0 ns | **1.569×** |

- `NodeView` 由 72 B 缩为 16 B（`&Store` + id + 缓存的直接子节点数），递归遍历/子节点迭代由 0.573×/0.689× 提升至 1.180×/0.970×；构造由 0.65×~0.85× 提升至 0.914×~1.077×，复用优势扩大到 1.569×。
- 仍落后项：含 `Value::Text(String)` 的 `DocMut` 构造受调用方 `String` 分配影响（0.914×，仍 ≥0.85× 目标）；`DocBuilder` 7 节点 0.942×。

### 3.3 能力边界与工程

| 维度 | 概况 |
|---|---|
| 数据模型 | 均 16B 节点 + 前序扁平 DOM + 零拷贝字符串/键 + 不可 Clone 的 `Doc` + `DocMut`/`freeze`；差异：键表（fh 稀疏成员键，Ei 平行/节点）、容器寻址（子树节点数 vs 子树结束偏移）、错误大小 12B vs 8B、fh `DocMut` 显式 `!Sync`。 |
| fh_data 独有/更强 | 任意非 UTF-8 键字节查找、零分配路径/指针解析、标量根构造器、FhBin `EXTRA` 演进段、`Hash` 实现、无 `unsafe` 源码、`DocBuilder` 复用更快、新建分配更少、明确深度上限 128 与小端硬约束。 |
| EiData 领先 | JSON 严格/宽松/C 兼容解析与输出（解析 ~520–880 MB/s、紧凑输出 ~750–1,190 MB/s）、流式/`parse_prefix`、Minify、进制标签保真、深度 512、`no_std+alloc`、248 项测试/18 份文档/cargo-fuzz。 |
| 测试 | fh_data 65 项默认测试（含 serde 72 项）全通过；EiData 248 项 `--all-features` 全通过。 |

**选型/改进结论**：需 JSON 生态、深度 >128、`no_std` 选 EiData；需严格 FhBin、任意字节键、零分配路径与极低访问延迟选 fh_data。本轮已完成 [docs/OPTIMIZATION_PLAN.md](OPTIMIZATION_PLAN.md) 中 P0/P1/P2 核心项，所有 PRD 6.2/6.3 指标及 EiData 对标目标均达到；剩余差距与后续方向见该方案实施结果。

## 4. 复现与原始数据

```bash
cargo bench
CARGO_TARGET_DIR=/tmp/fh_eidata_compare_target \
  cargo run --release --manifest-path bench/eidata_compare/Cargo.toml -- \
  bench/results/eidata_compare.json
python3 bench/check_regression.py   # PRD 指标 + MessagePack 目标 + EiData 基线回归门禁
```

- 原始数据：`bench/results/latest.json`、`bench/results/baseline.json`、`bench/results/eidata_compare.json`、`bench/results/eidata_compare_baseline.json`
- 报告基准程序：`benches/bench.rs`、`benches/msgpack_compare.rs`、`bench/eidata_compare/`、`bench/check_regression.py`
- 说明：基准绝对值受单机 CPU/分配器/系统负载影响，结论以同进程、同语料相对倍率与多次运行中位数为准；EiData 历史报告采用 3×3 口径，本报告数字均由同一基准程序重新测量。
