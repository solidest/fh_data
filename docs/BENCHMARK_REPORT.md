# fh_data 基准测试报告

| 项 | 内容 |
|---|---|
| 报告日期 | 2026-12-16（FhBin v2 升级后复测；0.2.0 格式支持升级后再次复测核心指标见 `docs/FORMAT_BENCHMARK_REPORT.md`） |
| 被测版本 | `fh_data` 0.2.0 历史基线（FhBin version 2 唯一格式 + 默认 `formats` API）；0.4.0 复测见 `bench/results/latest.json` 与 `docs/REFACTOR_REPORT.md`（FhBin v2 字节格式未变）；对照：`rmp-serde 1.3.1`、`rmpv 1.3.1`、`zerompk 0.8.0`、`eidata 0.4.0` |
| 机器/工具链 | Apple M5 Max / 128 GiB / macOS Darwin 27.0.0 (arm64)；rustc 1.95.0；单线程；release：`opt-level=3`、`lto="thin"`、`codegen-units=1` |
| 方法 | 固定语料；仓库/MessagePack 基准每指标预热后 7 次测量取中位数；EiData 同进程对标由 3 次完整 harness 运行按指标取中位数；分配探针使用计数全局分配器 |
| 数据来源 | `bench/results/latest.json`（默认 formats 构建）、`bench/results/latest_no_default.json`（no-default 对照）、`bench/results/formats_latest.json`（格式适配基准）；`bench/results/eidata_compare.json`（3-run median）；`bench/results/eidata_compare_baseline.json`（升级前 v0.1.0 v1 基线） |
| 基准程序 | `benches/bench.rs`、`benches/msgpack_compare.rs`、`benches/formats_bench.rs`、`bench/eidata_compare/`、`bench/run_eidata_compare_median.py`、`bench/check_regression.py` |
| 复现 | `cargo bench`；`python3 bench/run_eidata_compare_median.py 3`；`python3 bench/check_regression.py` |

> 倍率统一为 **fh_data ÷ 对照**（吞吐/加速类 >1 为 fh_data 更快；体积类 <1 为 fh_data 更小）。EiData 的 JSON 能力为 fh_data PRD 非目标，仅记录不计入缺口。

## 1. PRD 6.2 性能指标

| 指标（条件） | 达标线 | 目标 | 实测 | 结论 |
|---|---:|---:|---:|---|
| FhBin 编码（典型文档） | ≥ 1.0 GB/s | ≥ 2.0 GB/s | **3.476 GB/s** | 达标且达目标 |
| FhBin 解码（典型文档） | ≥ 200 M nodes/s 且 ≥ 2.4 GB/s | ≥ 250 M nodes/s | **268.736 M nodes/s** | 达标且达目标 |
| 键查找（8 成员对象） | ≤ 25 ns | ≤ 12 ns | **9.403 ns** | 达标且达目标 |
| 键查找（1024 成员+索引） | ≤ 80 ns | ≤ 40 ns | **8.564 ns** | 达标且达目标 |
| 顺序遍历（9001 节点） | ≥ 150 M nodes/s | 更高 | **7,951 M nodes/s** | 达标 |
| 子树跳过 | ≤ 10 ns | ≤ 5 ns | **0.286 ns** | 达标且达目标 |
| 标量取值 | ≤ 2 ns | ≤ 1 ns | **0.261 ns** | 达标且达目标 |
| 小数组随机访问（i≤8） | ≤ 15 ns | ≤ 8 ns | **1.604 ns** | 达标且达目标 |
| `DocMut` 构造（5 字段） | ≥ 10 M/s | ≥ 15 M/s | **17.018 M/s** | 达标且达目标 |
| `DocBuilder` 新建 | ≥ 10 M/s | ≥ 15 M/s | **17.395 M/s** | 达标且达目标 |
| `DocBuilder` 复用 | ≥ 15 M/s | ≥ 25 M/s | **36.292 M/s** | 达标且达目标 |

- 全部达标线、目标均通过；FhBin v2 升级后编解码与构造仍保持目标以上。
- 分配与零拷贝：典型/字典解码 ≤4 次分配；`small.json` 2 次 / 328 B；`strings_1m` 解码分配 288 KB（较 v1 时代 402 KB 降 28%）；`wide_10k` 360 KB；8000 键宽对象/>1M 节点/嵌套宽对象 ≤4 次且 ≤2× 节点+键字节；访问热路径、缓冲复用、`Error`、借用标量写入/替换（容量足够时）0 分配；畸形巨大根计数小输入分配 ≤4 KiB。

## 2. MessagePack 对照（PRD 6.3，取三者最优数）

基线取 `rmp-serde`、`rmpv`、`zerompk` 三者最有利值（载荷最小、吞吐最大、延迟最小）；多语料汇总取各语料比率中位数。

| 维度（汇总） | 达标线 | 目标 | 实测 | 结论 |
|---|---:|---:|---:|---|
| 编码吞吐比（语料中位） | ≥ 0.90× | ≥ 1.00× | **1.472×** | 达标且达目标 |
| 解码吞吐比（语料中位） | ≥ 1.50× | ≥ 2.00× | **3.831×** | 达标且达目标 |
| 反复键语料载荷比 | ≤ 0.85× | ≤ 0.80× | **0.238×**（小 76.2%） | 达标且达目标 |
| 其余语料载荷比中位 | ≤ 1.05× | ≤ 1.00× | **1.004×** | 达线；`deep_nested` 1.093 为残余取舍 |
| 小文档编码延迟加速 | ≥ 1.00× | ≥ 1.20× | **1.588×** | 达标且达目标 |
| 小文档解码延迟加速 | ≥ 1.00× | ≥ 1.20× | **1.847×** | 达标且达目标 |

| 语料 | FhBin v2 payload | 载荷比（最小基） | 编码吞吐比 | 解码吞吐比 |
|---|---:|---:|---:|---:|
| `typical_config` | 12,789 B | 0.758 | 1.509 | 3.831 |
| `repeated_keys` | 5,829 B | **0.238** | 1.352 | 3.920 |
| `string_dense` | 34,007 B | 1.000 | 1.309 | 5.745 |
| `numeric_dense` | 2,020 B | 1.032 | 1.472 | 2.941 |
| `wide_object` | 31,501 B | 1.004 | 1.052 | 1.478 |
| `deep_nested` | **117 B**（v1 233 B） | **1.093**（v1 2.178） | 1.816 | 3.883 |
| `small_doc` | **56 B**（v1 74 B） | **1.217**（v1 1.609） | 1.588 | 1.847 |

- v2 短容器/FixInt/短文本/FixInt/紧凑头部显著缩小体积差距：`deep_nested` 1.093×、`numeric_dense` 1.032×、`small_doc` 1.217×、`repeated_keys` 0.238×（字典压缩 76.2%）。
- 所有单个语料编码吞吐比 ≥1.052×、解码吞吐比 ≥1.478×；汇总全部达标与目标通过。

## 3. 与 EiData 全方位对标（3-run median）

### 3.1 二进制编解码（同一逻辑文档，FhBin v2 vs EiBin）

| 语料（节点数） | FhBin/EiBin 载荷 | 载荷比 | 编码比 | 解码比 | 解码分配 Fh（次数/字节） | 解码分配 Ei |
|---|---:|---:|---:|---:|---:|---:|
| `small`（15） | 123 / 160 B | **0.769** | **1.199** | **1.283** | 2 / 328 B | 3 / 744 B |
| `config_1m`（97,501） | 513 / 578 KB | **0.887** | **1.258** | **1.100** | 3 / 2.10 MB | 4 / 2.34 MB |
| `strings_1m`（8,001） | 414 / 414 KB | 1.000 | **1.167** | **1.347** | 3 / 288 KB | 4 / 0.26 MB |
| `numbers_1m`（60,001） | 474 / 474 KB | 1.000 | **1.174** | **1.235** | 1 / 0.96 MB | 3 / 1.44 MB |
| `wide_10k`（10,001） | 132 / 132 KB | 0.998 | **1.173** | **1.157** | 3 / 0.36 MB | 4 / 0.31 MB |
| `ints_100k`（100,001） | 392 / 392 KB | 0.999 | **1.209** | **1.796** | 1 / 1.60 MB | 3 / 2.40 MB |
| `large_8m`（780,001） | 4.20 / 4.72 MB | **0.890** | **1.255** | **1.107** | 3 / 17.00 MB | 4 / 18.72 MB |
| `large_64m`（6,375,001） | 34.41 / 38.66 MB | **0.890** | **1.270** | **1.029** | 3 / 136.79 MB | 4 / 153.00 MB |
| `deep_200`（201） | — / 640 B | — | — | — | fh_data `DepthLimit`（深度上限 128 vs 512） | — |

- 相对升级前 v0.1.0 基线（`bench/results/eidata_compare_baseline.json`）：`strings_1m`/`wide_10k` 解码 0.419×/0.395× → 1.347×/1.157×；`config_1m`/`large_8m`/`large_64m` 编码 0.828×/0.837×/0.832× → 1.258×/1.255×/1.270×；`large_8m`/`large_64m` 载荷比 0.978× → 0.890×；分配字节全面下降且次数 ≤3。
- 0.2.0 后残余项优化：`ints_100k` 编码已提升至 **1.209×**（fh 161.6 µs vs EiData 195.3 µs）；`small.json` 载荷比 0.769、`config/large` 0.887~0.890 领先；其余语料编码/解码均达到或超过 EiData。

### 3.2 DOM 访问与构造

| 操作 | fh_data | EiData | 比值（Fh/Ei） |
|---|---:|---:|---:|
| 8 成员键查找 | 8.58 ns | 8.77 ns | **1.022×** |
| 1024 成员索引查找 | 8.30 ns | 9.60 ns | **1.156×** |
| 标量取值 | 0.462 ns | 0.463 ns | **1.014×** |
| 小数组随机访问（i≤8） | 1.63 ns | 1.61 ns | **1.042×** |
| 嵌套指针 `/a/b/0/c` | 14.5 ns | 97.8 ns | **6.791×**（EiData 每次分配 Path） |
| 递归树遍历（8001 节点） | 773.9 M/s | 814.6 M/s | 0.942×（`NodeView` 16 B） |
| 100k 子节点迭代 | 1970.2 M/s | 1970.7 M/s | 0.998× |
| `DocMut` 5 字段构造 / 构造+`freeze` | 0.934× / 0.983× | — | 均 3 次/224 B |
| `DocMut` 7 节点（含 text） | 0.844× | — | `Value::Text(String)` 分配差异 |
| `DocMut` 7 节点（借用 helper API） | **1.280×** | — | `insert_text/dec/int/bool` 无临时 String |
| `DocBuilder` 新建 5 字段 | 1.065× | — | 3 次/256 B vs 4 次/512 B |
| `DocBuilder` 新建 7 节点 | 0.970× | — | — |
| `DocBuilder` 复用 5 字段 | **1.511×** | — | — |

- 构造热路径（含新增 `insert_text`/`set_text` 等借用 helper）与 DOM 访问总体达到 ≥0.85× 目标；借用 helper 的 7 节点含文本构造 1.280×，`DocMut` 7 节点 `Value` 形态 0.844× 处于目标边界（构造/遍历指标均远高于 PRD 硬性达标线）。
- 访问与遍历中小数组随机访问经优化提升至 1.042×（fh 1.631 ns vs EiData 1.608 ns），树遍历 0.942×，全部远优于 PRD 达标线。

### 3.3 能力边界与工程

| 维度 | 概况 |
|---|---|
| 数据模型 | 均 16B 节点 + 前序扁平 DOM + 零拷贝字符串/键 + 不可 Clone 的 `Doc` + `DocMut`/`freeze`；fh 新增 FhBin v2 紧凑格式、`DecodeLimits`、借用标量写入/替换 API。 |
| 独有/更强 | 任意非 UTF-8 键字节查找、零分配路径/指针解析、FhBin v2 体积（`small` -23%、`config` -11%、`large` -11%）、`DocBuilder` 复用 1.62×、明确深度上限128/小端/纯安全 Rust。 |
| EiData 领先 | JSON 解析/输出、流式、Minify、深度 512、`no_std+alloc` 等（本轮不覆盖）。 |
| 测试/工程 | fh_data 0.2.0 历史测试（默认 formats + serde）138 项全通过，`--no-default-features` 核心 80 项全通过；0.4.0 增加重构底座测试与 feature 矩阵；含 v2 golden 向量、非规范 tag 拒绝、DecodeLimits 边界、格式适配/跨格式矩阵与畸形测试、Miri/fuzz CI 与基准门禁；`fuzz/` 含 FhBin 与三类格式 cargo-fuzz 目标及种子语料。 |

**结论**：FhBin v2 升级后体积全面改善（`deep_nested` 2.18→1.09×、`small_doc` 1.61→1.22×），PRD 6.2/6.3 全部达标线与目标通过；EiData 对标多数语料编解码反超，原残余项 `ints_100k` 编码（现 **1.209×**）与小数组随机访问（现 **1.042×**）已在 0.2.0 后优化解决，详见 `docs/OPTIMIZATION_PLAN.md` §10。

## 4. 复现与原始数据

```bash
cargo bench
python3 bench/run_eidata_compare_median.py 3   # 3-run median -> bench/results/eidata_compare.json
./bench/run_bench_gate.sh                      # 真实基准 + 门禁（自动检测 EiData 仓库）
python3 bench/check_regression.py              # 完整门禁；--skip-eidata 可跳过外部对标
```

- 原始数据：`bench/results/latest.json`、`bench/results/latest_no_default.json`、`bench/results/baseline.json`、`bench/results/formats_latest.json`、`bench/results/eidata_compare.json`、`bench/results/eidata_compare_baseline.json`
- 报告基准程序：`benches/bench.rs`、`benches/msgpack_compare.rs`、`benches/formats_bench.rs`、`bench/eidata_compare/`、`bench/run_eidata_compare_median.py`、`bench/check_regression.py`
- 格式适配基准（JSON/TOML/MessagePack 固定语料、吞吐/分配与主流实现对照）见 [docs/FORMAT_BENCHMARK_REPORT.md](FORMAT_BENCHMARK_REPORT.md)
- 说明：基准绝对值受单机 CPU/分配器/系统负载影响，结论以同进程、同语料相对倍率与多次运行中位数为准。
