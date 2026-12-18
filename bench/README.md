# 基准说明

人类可读的核心汇总报告见 [`docs/BENCHMARK_REPORT.md`](../docs/BENCHMARK_REPORT.md)（含 MessagePack 对照与 EiData 对标）。当前被测版本为 **fh_data 0.4.0**（FhBin version 2 + 默认 `formats` 接口，格式与 `serde` 已解耦）；`bench/results/eidata_compare_baseline.json` 保留 v0.1.0（FhBin v1）升级前对标基线用于对比。格式适配（JSON / TOML / MessagePack）使用独立的固定语料基准与报告 [`docs/FORMAT_BENCHMARK_REPORT.md`](../docs/FORMAT_BENCHMARK_REPORT.md)，结果写入 `bench/results/formats_latest.json`（基线快照 `bench/results/formats_baseline.json`，`check_regression.py` 校验固定语料校验和、吞吐与分配次数门禁），与核心 FhBin 指标隔离。

0.4.0 新增重构能力基准 `benches/refactor_bench.rs` → `bench/results/refactor_latest.json`（基线 `refactor_baseline.json`，门禁校验 SourceMap 覆盖率/内存/开销、流式摘要与遍历零分配、diff/patch 往返与吞吐），汇总见 `docs/REFACTOR_REPORT.md` §3。

基准采用固定语料、单线程、`--release` / bench 构建配置（`opt-level=3`、`lto="thin"`、`codegen-units=1`），每个指标运行 7 次测量并取中位数；每次运行先做 CPU 频率预热。完整环境信息、依赖版本、各语料完整结果与达标判定写入 `bench/results/latest.json`，初始基线快照保存在 `bench/results/baseline.json`。EiData 对标推荐使用多次完整运行的中位数：

```bash
cargo bench                                    # 核心 FhBin 基准 + MessagePack 对照 + 格式基准 + 重构基准
cargo bench --bench formats_bench              # 仅运行 JSON / TOML / MessagePack 格式基准 -> bench/results/formats_latest.json
cargo bench --bench refactor_bench             # 仅运行 SourceMap/diff-patch/稳定哈希/流式遍历基准 -> bench/results/refactor_latest.json
cargo bench --no-default-features --bench bench --bench msgpack_compare  # no-default 核心对照（按需另存为 bench/results/latest_no_default.json）
python3 bench/run_eidata_compare_median.py 3   # 3 次完整 harness，按指标取中位数 -> bench/results/eidata_compare.json
./bench/run_bench_gate.sh                      # 真实基准 + 门禁（自动检测外部 EiData 仓库；缺失时显式跳过）
python3 bench/tracing_overhead.py              # 3-run 无 subscriber tracing 开销/分配门禁 -> bench/results/tracing_overhead.json
python3 bench/check_regression.py              # 已提交制品/基线门禁；--skip-eidata 可显式跳过外部对标
```

`bench/eidata_compare/` 需要外部 EiData 仓库（`Cargo.toml` path 依赖）；不可用时 `run_bench_gate.sh` 与 `check_regression.py` 会记录跳过原因。CI 工作流：

- `.github/workflows/ci.yml`：fmt / clippy / examples / feature 矩阵 / 已提交制品门禁（无外部 EiData 时 `--skip-eidata`）。
- `.github/workflows/bench.yml`：在带 `self-hosted, macOS, benchmark` 标签的固定机器运行真实基准门禁。
- `.github/workflows/nightly.yml`：Miri + cargo-fuzz（`fuzz/` 含 v2 种子语料）。

## 当前结果摘要

- PRD 6.2 全部达标线与目标通过（0.2.0 默认 formats 构建复测）：编码 3.476 GB/s、解码 268.736 M nodes/s、`DocMut` 构造 17.018 M/s、`DocBuilder` 新建/复用 17.395 / 36.292 M/s；`--no-default-features` 核心构建同样全部通过（编码 3.496 GB/s、解码 275.175 M nodes/s）。
- PRD 6.3（三实现最优基线）全部目标通过：编码吞吐比中位 1.472×、解码中位 3.831×、`small_doc` 编解码延迟加速 1.588× / 1.847×；v2 载荷比 `deep_nested` 1.093×（v1 2.178×）、`numeric_dense` 1.032×、`small_doc` 1.217×、`repeated_keys` 0.238×（压缩 76.2%）；其余语料载荷比中位 1.004。
- EiData 对标（3-run median）：`strings_1m`/`wide_10k` 编解码 1.17×/1.36×、1.15×/1.17×，`config/large` 编码约 1.26×，`large` 解码 1.07×~1.20×，`small` 载荷/解码 0.769× / 1.28×（328 B / 2 次分配），`strings_1m` 解码分配 288 KB（较 v1 基线 -28%）；构造与遍历/访问总体 ≥0.85×（借用 helper 7 节点构造 1.323×）。残余弱项：`ints_100k` 编码约 0.881×、小数组随机访问 0.906×。
- 回归门禁：`check_regression.py` 对比 EiData 基线与 PRD/MessagePack/格式/tracing 开销判定，支持 `--skip-eidata` 与缺失制品自动跳过，并输出解码分配变化。`bench/results/tracing_overhead.json` 记录 0.3.0 tracing 基线无 subscriber 额外开销（全部 ≤0.13%，门禁 ≤1%）与分配无新增对比。
- 格式适配基准（0.4.0，TOML 迁移 `toml_edit`、无 serde 依赖）：JSON 解析 0.419–1.678 GB/s、生成 0.314–1.063 GB/s；MessagePack 解析 0.317–3.726 GB/s（零拷贝）、生成 0.397–2.348 GB/s；TOML 解析 0.028–0.248 GB/s（32–8,804 次分配，较 `toml` 0.8 基线下降）、生成 0.205–0.668 GB/s（基线记录，非核心达标项）。完整数据与对照见 `bench/results/formats_latest.json` 与 [`docs/FORMAT_BENCHMARK_REPORT.md`](../docs/FORMAT_BENCHMARK_REPORT.md)。
- 重构能力基准（0.4.0）：100,001 节点流式遍历 134.1 M nodes/s（0 分配）；流式稳定哈希 0.324 GB/s（0 分配，与一次性摘要一致）；diff 84,026 entries/s、patch 4,104 docs/s；JSON/TOML SourceMap 解析开销 ×2.14/×1.10，覆盖 100% 节点；详见 [`docs/REFACTOR_REPORT.md`](../docs/REFACTOR_REPORT.md)。
- 依赖裁剪（0.4.0）：`formats` 依赖闭包 38→20 行，不再传递引入 `serde`/`serde_json`/`rmp-serde`/`toml`；`json`/`msgpack`/`schema` 无第三方依赖。
