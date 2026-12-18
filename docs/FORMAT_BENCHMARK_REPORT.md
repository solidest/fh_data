# fh_data 格式适配基准报告（JSON / TOML / MessagePack）

| 项 | 内容 |
|---|---|
| 报告日期 | 2026-12-18 |
| 被测版本 | `fh_data` 0.4.0（默认 `formats`，不含 `serde`；TOML 解析器 `toml_edit` 0.22.27） |
| 对照实现 | `serde_json 1.0.157`（JSON）；`rmp-serde 1.3.1` / `rmpv 1.3.1` / `zerompk 0.8.0`（MessagePack，取三者最有利值）；`toml` 0.8.23 已移出库依赖（0.4.0 起仅 `toml_edit` 解析） |
| 机器 / 工具链 | Apple M5 Max / macOS (aarch64)；rustc 1.95.0 (59807616e 2026-04-14)；单线程；release：`opt-level=3`、`lto="thin"`、`codegen-units=1` |
| 方法 | 固定确定性语料（无随机）；每指标预热后 7 次测量取中位数；吞吐按序列化输入字节 / 耗时计算（1 byte/ns = 1 GB/s）；计数全局分配器记录单次调用的分配次数与累计分配字节；与核心 FhBin 基准隔离 |
| 数据来源 | `bench/results/formats_latest.json`（基线 `bench/results/formats_baseline.json`，`check_regression.py` 校验固定语料/吞吐/分配门禁）；核心结果 `bench/results/latest.json`；重构能力基准 `bench/results/refactor_latest.json` |
| 基准程序 | `benches/formats_bench.rs`（`cargo bench --bench formats_bench`） |

> 说明：解析吞吐按输入字节数计，生成吞吐同样按生成文本/字节数计；分配字节为单次调用中所有堆分配（含结果文档/输出缓冲）的累计请求字节，不包含分配器元数据与释放。0.4.0 使用 `toml_edit` 的 `parse`/`unbounded` 特性保留源 span，格式 feature 不再传递启用 `serde`；核心/MessagePack/格式/tracing/重构门禁全部通过。

## 1. 固定语料

| 语料 | 内容 | `input_bytes` (JSON / TOML / MsgPack) | 节点数 |
|---|---|---:|---:|
| `array_dense` | single array of 2000 integers | 10695 / 12693 / 5933 | 2002 |
| `config` | nested config with sub-tables and 12-element array of objects | 953 / 1088 / 739 | 77 |
| `object_dense` | single object with 500 ordered members | 11629 / 11628 / 9655 | 501 |
| `small_doc` | 3-member object with scalar and small array values | 72 / 72 / 53 | 8 |
| `string_dense` | array of 100 medium strings with unicode and escapes | 8211 / 8309 / 7910 | 102 |

每个语料由同一内存文档生成三种格式，解析结果与源文档做等值断言；FNV-1a 校验和记录于 `formats_latest.json` 便于复现核对。

## 2. fh_data 适配器结果（0.4.0）

### JSON

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 10695 | 0.615 / 17380 / 11 / 65536 | 0.764 / 13990 / 1 / 16054 |
| `config` | 953 | 0.519 / 1836 / 10 / 4992 | 0.369 / 2582 / 1 / 1113 |
| `object_dense` | 11629 | 1.053 / 11041 / 16 / 32640 | 0.679 / 17134 / 2 / 20562 |
| `small_doc` | 72 | 0.419 / 172 / 3 / 256 | 0.314 / 229 / 1 / 128 |
| `string_dense` | 8211 | 1.678 / 4892 / 16 / 20541 | 1.063 / 7726 / 1 / 8553 |

### TOML

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 12693 | 0.028 / 446993 / 8804 / 1416746 | 0.577 / 21990 / 12 / 32760 |
| `config` | 1088 | 0.044 / 24612 / 405 / 108829 | 0.371 / 2931 / 9 / 3247 |
| `object_dense` | 11628 | 0.078 / 148888 / 2164 / 1021750 | 0.668 / 17397 / 13 / 49142 |
| `small_doc` | 72 | 0.033 / 2172 / 32 / 7980 | 0.205 / 352 / 5 / 248 |
| `string_dense` | 8309 | 0.248 / 33450 / 427 / 85573 | 0.533 / 15580 / 10 / 18639 |

### MessagePack

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 5933 | 0.593 / 10007 / 11 / 65536 | 0.775 / 7653 / 1 / 8046 |
| `config` | 739 | 0.518 / 1427 / 10 / 4992 | 0.584 / 1265 / 1 / 805 |
| `object_dense` | 9655 | 1.038 / 9301 / 16 / 32640 | 0.913 / 10576 / 2 / 18558 |
| `small_doc` | 53 | 0.317 / 167 / 3 / 256 | 0.397 / 133 / 1 / 96 |
| `string_dense` | 7910 | 3.726 / 2123 / 7 / 4096 | 2.348 / 3368 / 1 / 8145 |

观察：

- JSON 解析 0.419–1.678 GB/s，生成 0.314–1.063 GB/s；单次解析分配 3–16 次，生成 1–2 次。`string_dense` 转义解析仍低于 `serde_json`（无 SIMD、逐字节转义检查）。
- TOML 解析 0.028–0.248 GB/s、32–8,804 次分配（`array_dense` 8,804、`object_dense` 2,164、`small_doc` 32，均较 0.2.0 `toml` 0.8 基线下降）；生成 0.205–0.668 GB/s、5–13 次分配。按方案定位为基线记录，不作为核心性能达标线。
- MessagePack 解析 0.317–3.726 GB/s（零拷贝借用输入），生成 0.397–2.348 GB/s；`config` 解析 10 次/5 KB，生成 1 次。对象键按 `str`/`bin` 字节语义保持往返。
- 所有格式输出均为确定性；JSON/MessagePack 零拷贝借用与 owned 无复制由指针归属测试锁定；0.4.0 `*_with_source` 仅在显式请求时记录 span，普通解析路径零额外分配。

## 3. 与主流同类实现对照

### 3.1 JSON vs `serde_json`（同一输入，解析到各自 Value/Doc）

| 语料 | fh_data 解析 GB/s | serde_json 解析 GB/s | 解析比 | fh_data 生成 GB/s | serde_json 生成 GB/s | 生成比 |
|---|---:|---:|---:|---:|---:|---:|
| `array_dense` | 0.615 | 0.577 | 1.07× | 0.764 | 1.187 | 0.64× |
| `config` | 0.519 | 0.304 | 1.71× | 0.369 | 0.892 | 0.41× |
| `object_dense` | 1.053 | 0.268 | 3.93× | 0.679 | 1.697 | 0.40× |
| `small_doc` | 0.419 | 0.227 | 1.85× | 0.314 | 0.859 | 0.37× |
| `string_dense` | 1.678 | 2.162 | 0.78× | 1.063 | 2.277 | 0.47× |

### 3.2 MessagePack vs `rmp-serde` / `rmpv` / `zerompk` 最优值

| 语料 | fh_data 解析 GB/s | 最优对照解析 GB/s | 解析比 | fh_data 生成 GB/s | 最优对照生成 GB/s | 生成比 |
|---|---:|---:|---:|---:|---:|---:|
| `array_dense` | 0.593 | 0.592 | 1.00× | 0.775 | 1.549 | 0.50× |
| `config` | 0.518 | 0.617 | 0.84× | 0.584 | 1.217 | 0.48× |
| `object_dense` | 1.038 | 1.136 | 0.91× | 0.913 | 3.235 | 0.28× |
| `small_doc` | 0.317 | 0.420 | 0.75× | 0.397 | 0.382 | 1.04× |
| `string_dense` | 3.726 | 3.979 | 0.94× | 2.348 | 8.125 | 0.29× |

- JSON 解析比中位 1.71×，生成比中位 0.41×；MessagePack 解析比中位 0.91×，生成比中位 0.48×（单次本机运行参考值；门禁校验固定语料/吞吐下限/分配容差）。
- 对照实现直接解析到/编码自各自通用 `Value` 表示；fh_data 为自有严格适配器。生成侧差距为无 SIMD/逐字节/容量预估策略的已知空间，不影响正确性与核心 FhBin 性能。

## 4. 核心 FhBin 性能与依赖裁剪

- 0.4.0 未改动 FhBin v2 字节格式与核心编解码路径；`cargo bench --bench bench` 与 `--no-default-features` 核心测试全部通过 PRD 6.2 达标线/目标（见 `bench/results/latest.json`、`docs/BENCHMARK_REPORT.md`）。`check_regression.py --skip-eidata` 同时校验 PRD 6.2/6.3、格式、tracing 与重构基准门禁并通过。
- 格式与 `serde` 解耦：`cargo tree --no-default-features --features formats -e normal` 依赖闭包 0.3.0 的 38 行 → 0.4.0 的 20 行（`serde`/`serde_json`/`rmp-serde`/`toml` 移出）；`json`/`msgpack`/`schema` 单独启用无第三方依赖；`toml` 仅引入 `toml_edit` 最小解析特性。
- 同机 probe release 二进制（引用 JSON/TOML 导入导出，strip/lto=thin，缓存命中单次参考）：629,456 B → 611,568 B（约 -2.8%），构建墙钟约 5.3 s 基本不变；详见 `docs/REFACTOR_REPORT.md` §3.3。

## 5. 复现

```bash
cargo bench --bench formats_bench            # 生成 bench/results/formats_latest.json
cargo bench --bench refactor_bench           # 生成 bench/results/refactor_latest.json
cargo bench                                  # 核心 FhBin/访问/构造 + MessagePack 对照 + 格式 + 重构基准
cargo bench --no-default-features --bench bench --bench msgpack_compare  # 核心 no-default 对照
python3 bench/tracing_overhead.py            # 无 subscriber tracing 开销门禁
python3 bench/check_regression.py --skip-eidata  # 仓库基准门禁（无外部 EiData 时）
```

*报告结束。*
