# 基准说明

人类可读的汇总报告见 [`docs/BENCHMARK_REPORT.md`](../docs/BENCHMARK_REPORT.md)（含 MessagePack 对照与 EiData 对标；EiData 基准程序在 `bench/eidata_compare/`，原始数据在 `bench/results/eidata_compare.json`）。

基准采用固定语料、单线程、`--release` / bench 构建配置（`opt-level=3`、`lto="thin"`、`codegen-units=1`），每个指标运行 7 次测量并取中位数；每次运行先做 CPU 频率预热。完整环境信息、依赖版本、各语料完整结果与达标判定写入 `bench/results/latest.json`，初始基线快照保存在 `bench/results/baseline.json`（与 `latest.json` 同结构，可用于回归对比）；EiData 对标基线与当前结果分别保存在 `bench/results/eidata_compare_baseline.json` 与 `bench/results/eidata_compare.json`。

## 复现

```bash
cargo bench
# 可选：EiData 同进程对标（依赖外部 EiData 仓库路径）
CARGO_TARGET_DIR=/tmp/fh_eidata_compare_target \
  cargo run --release --manifest-path bench/eidata_compare/Cargo.toml -- \
  bench/results/eidata_compare.json
# 回归门禁：PRD 6.2/6.3 + EiData 关键指标（无外部对标制品或 --skip-eidata 时显式跳过 EiData 段）
python3 bench/check_regression.py
python3 bench/check_regression.py --skip-eidata
```

该命令运行两个基准目标：

1. `benches/bench.rs`（`fh_data_bench`）：PRD 6.2 全部指标
   - 典型文档：1000 条 device 记录（object 内含 int/text/dec/bool/array），9001 节点，编码后约 122 KB（约 13.6 字节/节点）；用于编码/解码吞吐。
   - 8 成员对象键查找、1024 成员大对象 + `ObjectIndex` 查找、顺序遍历、子树跳过、标量取值、小数组随机下标访问（i ≤ 8）。
   - 构造吞吐：5 成员小对象，分别为 `DocMut::empty_object` + `insert`、`DocBuilder::new` 新建、`DocBuilder` 通过 `recycle` 复用。
2. `benches/msgpack_compare.rs`（`msgpack_compare`）：PRD 6.3 与主流 MessagePack 实现对照
   - 对照实现：`rmp-serde`（通用 serde 实现，解码目标为 `serde_json::Value`）、`rmpv`（树/Value 模型实现）与 `zerompk`（零依赖、no_std 兼容的 MessagePack 实现，Value 树模型）。
   - 语料：`typical_config`、`repeated_keys`（高键重复度）、`string_dense`、`numeric_dense`、`wide_object`（1024 成员）、`deep_nested`（100 层嵌套）、`small_doc`（5 成员小对象）。
   - 记录载荷字节数、相对共享逻辑数据体积的编码/解码吞吐、小文档单次编解码延迟；**所有对照取三者最优数**（载荷取最小、吞吐取最大、延迟取最小）计算比率。
   - 吞吐对比使用相同语料的共享逻辑数据体积，同时报告按各自载荷字节计算的吞吐，避免载荷体积差异干扰速度比较。

## 当前结果与说明

- PRD 6.2 全部达标线与目标通过（最近一次结果：编码 3.77 GB/s、解码 258 M nodes/s / 3.50 GB/s、`DocMut` 构造 16.5 M/s、`DocBuilder` 新建/复用 16.6 / 35.2 M/s）。
- PRD 6.3（三实现最优基线）全部目标通过：编码吞吐比中位 1.367×、解码吞吐比中位 3.444×、`wide_object` 编解码 1.147× / 1.746×、`small_doc` 编解码延迟加速 1.563× / 1.504×；重复键载荷比 0.270×。
- 剩余偏差：FhBin v1 载荷在 `deep_nested`（2.178×）、`numeric_dense`（1.068×）、`small_doc`（1.609×）大于 MessagePack 最优，源于 v1 不引入极短容器/小整数内联变体；v2 体积评审见 `docs/adr/0001-fhbin-v2-format.md`（暂缓实施，当前不改变 v1 字节输出）。
- EiData 对标最近结果：宽对象/字符串解码 1.19×~1.23×，`small` 解码 1.18×（328 B / 2 次分配）；容器/大规模编码 1.04×~1.29×；`large_8m`/`large_64m` 解码约 0.96×/0.98× 仍略落后；构造与遍历达到 ≥0.85× 目标。
- `bench/check_regression.py` 对比基线检查关键指标（绝对与配对比率双重确认，避免机器频率/负载漂移误报），并输出分配次数/字节变化；CI 在缺少外部 EiData 仓库时显式跳过 EiData 段并校验已提交制品。
