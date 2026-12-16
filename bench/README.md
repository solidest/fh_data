# 基准说明

人类可读的汇总报告见 [`docs/BENCHMARK_REPORT.md`](../docs/BENCHMARK_REPORT.md)（含 MessagePack 对照与 EiData 对标）。当前被测格式为 **FhBin version 2**；`bench/results/eidata_compare_baseline.json` 保留 v0.1.0（FhBin v1）升级前对标基线用于对比。

基准采用固定语料、单线程、`--release` / bench 构建配置（`opt-level=3`、`lto="thin"`、`codegen-units=1`），每个指标运行 7 次测量并取中位数；每次运行先做 CPU 频率预热。完整环境信息、依赖版本、各语料完整结果与达标判定写入 `bench/results/latest.json`，初始基线快照保存在 `bench/results/baseline.json`。EiData 对标推荐使用多次完整运行的中位数：

```bash
cargo bench
python3 bench/run_eidata_compare_median.py 3   # 3 次完整 harness，按指标取中位数 -> bench/results/eidata_compare.json
./bench/run_bench_gate.sh                      # 真实基准 + 门禁（自动检测外部 EiData 仓库；缺失时显式跳过）
python3 bench/check_regression.py              # 已提交制品/基线门禁；--skip-eidata 可显式跳过外部对标
```

`bench/eidata_compare/` 需要外部 EiData 仓库（`Cargo.toml` path 依赖）；不可用时 `run_bench_gate.sh` 与 `check_regression.py` 会记录跳过原因。CI 工作流：

- `.github/workflows/ci.yml`：fmt / clippy / examples / feature 矩阵 / 已提交制品门禁（无外部 EiData 时 `--skip-eidata`）。
- `.github/workflows/bench.yml`：在带 `self-hosted, macOS, benchmark` 标签的固定机器运行真实基准门禁。
- `.github/workflows/nightly.yml`：Miri + cargo-fuzz（`fuzz/` 含 v2 种子语料）。

## 当前结果摘要

- PRD 6.2 全部达标线与目标通过：编码 3.76 GB/s（复用 3.75）、解码 270.4 M nodes/s / 3.57 GB/s、`DocMut` 构造 17.3 M/s、`DocBuilder` 新建/复用 17.9 / 37.7 M/s。
- PRD 6.3（三实现最优基线）全部目标通过：编码吞吐比中位 1.302×、解码中位 3.846×、`small_doc` 编解码延迟加速 1.528× / 1.710×；v2 载荷比 `deep_nested` 1.093×（v1 2.178×）、`numeric_dense` 1.032×、`small_doc` 1.217×、`repeated_keys` 0.238×（压缩 76.2%）；其余语料载荷比中位 1.004。
- EiData 对标（3-run median）：`strings_1m`/`wide_10k` 编解码 1.17×/1.36×、1.15×/1.17×，`config/large` 编码约 1.26×，`large` 解码 1.07×~1.20×，`small` 载荷/解码 0.769× / 1.28×（328 B / 2 次分配），`strings_1m` 解码分配 288 KB（较 v1 基线 -28%）；构造与遍历/访问总体 ≥0.85×（借用 helper 7 节点构造 1.323×）。残余弱项：`ints_100k` 编码约 0.881×、小数组随机访问 0.906×。
- 回归门禁：`check_regression.py` 对比 EiData 基线与 PRD/MessagePack 判定，支持 `--skip-eidata` 与缺失制品自动跳过，并输出解码分配变化。
