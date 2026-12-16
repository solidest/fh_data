# 基准说明

人类可读的汇总报告见 [`docs/BENCHMARK_REPORT.md`](../docs/BENCHMARK_REPORT.md)（含 MessagePack 对照与 EiData 对标；EiData 基准程序在 `bench/eidata_compare/`，原始数据在 `bench/results/eidata_compare.json`）。

基准采用固定语料、单线程、`--release` / bench 构建配置（`opt-level=3`、`lto="thin"`、`codegen-units=1`），每个指标运行 7 次测量并取中位数；每次运行先做 CPU 频率预热。完整环境信息、依赖版本、各语料完整结果与达标判定写入 `bench/results/latest.json`，初始基线快照保存在 `bench/results/baseline.json`（与 `latest.json` 同结构，可用于回归对比）。

## 复现

```bash
cargo bench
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

## 当前基线偏差说明

- PRD 6.2 全部达标线通过；未达到"目标"的项：
  - 解码吞吐在目标线附近波动（多次运行约 248–260 M nodes/s，达标线 ≥200，目标 ≥250）。
  - 可变文档小对象构造约 12 M 对象/s（达标线 ≥10，目标 ≥15）：全新 `DocMut` 需要 nodes/keys/buf 三次独立 `Vec` 分配及释放，分配器开销占主导。
  - 追加式构造新建约 14 M 对象/s（达标线 ≥10，目标 ≥15，接近；复用模式约 26 M 对象/s 达到目标）。
- PRD 6.3 汇总达标线全部通过；按三实现最优基线，未达"目标"的项与偏差：
  - 编码吞吐比中位 0.935×（达标线 ≥0.90×，目标 ≥1.00× 未达）：`zerompk` 在多数语料最快；`typical_config`（0.843×）与 `repeated_keys`（0.645×）受键字典哈希/查找开销影响，`numeric_dense`/`string_dense`/`wide_object` 约 0.93–0.94×；`deep_nested`（2.202×）与 `small_doc`（1.504×）仍领先。
  - 小文档解码延迟加速 1.081×（达标线 ≥1.00×，目标 ≥1.20× 未达）：`zerompk` 小文档解码 88.0 ns 与 `fh_data` 81.4 ns 接近；小文档编码加速 1.504× 达目标。
  - 解码吞吐汇总中位 2.855× 达目标；但 `wide_object` 解码吞吐比 0.601×（`zerompk` 借用式 Value 解码更快）。
  - 其余语料载荷体积比中位 1.011× 满足 ≤1.05 达标线未达 ≤1.00 目标：`deep_nested` 约 2.18×（每层 `tag+varint(1)` 2 字节 vs MessagePack fixarray 1 字节）、`numeric_dense` 约 1.07×（`tag+zigzag varint` vs fixint/uint16）、`small_doc` 约 1.61×（5 个短键内联 + 固定 tag）；按 DESIGN 已决问题 6，version 1 不引入极短容器/小整数内联变体，若需压缩须递增格式版本。
