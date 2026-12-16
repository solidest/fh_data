# fh_data 格式适配基准报告（JSON / TOML / MessagePack）

| 项 | 内容 |
|---|---|
| 报告日期 | 2026-12-16 |
| 被测版本 | `fh_data` 0.2.0（默认 `formats` + `serde`） |
| 对照实现 | `serde_json 1.0.157`（JSON）；`rmp-serde 1.3.1` / `rmpv 1.3.1` / `zerompk 0.8.0`（MessagePack，取三者最有利值）；`toml 0.8.23`（TOML 仅作为解析实现依赖，无直接对照） |
| 机器 / 工具链 | Apple M5 Max / 128 GiB / macOS Darwin 27.0.0 (arm64)；rustc 1.95.0；单线程；release：`opt-level=3`、`lto="thin"`、`codegen-units=1` |
| 方法 | 固定确定性语料（无随机）；每指标预热后 7 次测量取中位数；吞吐按序列化输入字节 / 耗时计算（1 byte/ns = 1 GB/s）；计数全局分配器记录单次调用的分配次数与累计分配字节；与核心 FhBin 基准隔离 |
| 数据来源 | `bench/results/formats_latest.json`；核心未回归结果 `bench/results/latest.json` 与 `bench/results/latest_no_default.json` |
| 基准程序 | `benches/formats_bench.rs`（`cargo bench --bench formats_bench`） |

> 说明：解析吞吐按输入字节数计，生成吞吐同样按生成文本/字节数计；分配字节为单次调用中所有堆分配（含结果文档/输出缓冲）的累计请求字节，不包含分配器元数据与释放。核心零回归门禁：`cargo bench` + `python3 bench/check_regression.py` 全部通过（PRD 6.2 / 6.3 达标线与目标均通过；EiData 外部基线对比仅有 3 项未见双向确认的波动警告）。

## 1. 固定语料

| 语料 | 内容 | JSON 字节 | TOML 字节 | MessagePack 字节 | 节点数 |
|---|---|---:|---:|---:|---:|
| `small_doc` | 5 字段小对象（标量 + 小数组） | 72 | 72 | 53 | 8 |
| `config` | 典型嵌套配置（子表 + 12 元素对象数组） | 953 | 1088 | 739 | 77 |
| `array_dense` | 单数组 2000 个整数 | 10695 | 12693 | 5933 | 2002 |
| `object_dense` | 单对象 500 个有序成员 | 11629 | 11628 | 9655 | 501 |
| `string_dense` | 100 个中长字符串（含 Unicode 与转义字符） | 8211 | 8309 | 7910 | 102 |

每个语料由同一内存文档生成三种格式，解析结果与源文档做等值断言；FNV-1a 校验和记录于 `formats_latest.json` 便于复现核对。

## 2. fh_data 适配器结果


### JSON

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 10695 | 0.718 / 14900 / 11 / 65536 | 0.855 / 12509 / 1 / 16054 |
| `config` | 953 | 0.652 / 1462 / 10 / 4992 | 0.416 / 2290 / 1 / 1113 |
| `object_dense` | 11629 | 1.210 / 9609 / 16 / 32640 | 0.722 / 16109 / 2 / 20562 |
| `small_doc` | 72 | 0.458 / 157 / 3 / 256 | 0.343 / 210 / 1 / 128 |
| `string_dense` | 8211 | 1.736 / 4731 / 16 / 20541 | 1.154 / 7115 / 1 / 8553 |

### TOML

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 12693 | 0.029 / 440240 / 8816 / 1711708 | 0.578 / 21950 / 12 / 32760 |
| `config` | 1088 | 0.041 / 26448 / 613 / 127569 | 0.423 / 2574 / 9 / 3247 |
| `object_dense` | 11628 | 0.065 / 179805 / 3680 / 1241144 | 0.671 / 17327 / 13 / 49142 |
| `small_doc` | 72 | 0.032 / 2245 / 49 / 9452 | 0.251 / 287 / 5 / 248 |
| `string_dense` | 8309 | 0.303 / 27458 / 435 / 104054 | 0.746 / 11140 / 10 / 18639 |

### MSGPACK

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 5933 | 0.622 / 9537 / 11 / 65536 | 0.782 / 7585 / 1 / 8046 |
| `config` | 739 | 0.635 / 1163 / 10 / 4992 | 0.692 / 1068 / 1 / 805 |
| `object_dense` | 9655 | 1.147 / 8421 / 16 / 32640 | 0.928 / 10403 / 2 / 18558 |
| `small_doc` | 53 | 0.400 / 133 / 3 / 256 | 0.456 / 116 / 1 / 96 |
| `string_dense` | 7910 | 4.500 / 1758 / 7 / 4096 | 2.960 / 2673 / 1 / 8145 |

观察：

- JSON 解析 4/5 语料快于 `serde_json`（0.46–1.21 GB/s）；`string_dense` 为 1.74 GB/s vs 2.23 GB/s，转义解析仍有差距。JSON 解析分配从优化前的 214 次/39 KB 降至 16 次/20.5 KB（复用转义暂存 + 无逐字符串分配）。
- JSON 生成 0.34–1.15 GB/s，输出为 1–2 次分配（容量预估 + 直接写入目标缓冲）；较 `serde_json` 的 1.1–2.5 GB/s 仍有输出热路径差距（无 SIMD、逐字节转义检查）。
- MessagePack 解码 0.40–4.50 GB/s，零拷贝借用输入；`string_dense` 仅 7 次分配/4 KB，`config` 10 次/5 KB。生成 0.46–2.96 GB/s，1–2 次输出分配，整数最短 tag、`Dec` 固定 f64 位型。
- TOML 解析 0.029–0.303 GB/s（约 49–8816 次分配），主要为 `toml` crate 构造中间 `Value` 树的开销；生成 0.25–0.75 GB/s，5–13 次分配。按升级方案定位，TOML 记录基线，不作为核心性能达标线。
- 所有格式输出均为确定性；JSON/MessagePack 零拷贝借用与 owned 无复制已由指针归属测试锁定（见 `tests/format_json.rs`、`tests/format_msgpack.rs`）。

## 3. 与主流同类实现对照

### 3.1 JSON vs `serde_json`（同一输入，解析到各自 Value/Doc）

| 语料 | fh_data 解析 GB/s | serde_json 解析 GB/s | 解析比 | fh_data 生成 GB/s | serde_json 生成 GB/s | 生成比 |
|---|---:|---:|---:|---:|---:|---:|
| `array_dense` | 0.718 | 0.652 | 1.10× | 0.855 | 1.307 | 0.65× |
| `config` | 0.652 | 0.400 | 1.63× | 0.416 | 1.108 | 0.38× |
| `object_dense` | 1.210 | 0.275 | 4.40× | 0.722 | 1.744 | 0.41× |
| `small_doc` | 0.458 | 0.300 | 1.53× | 0.343 | 1.107 | 0.31× |
| `string_dense` | 1.736 | 2.232 | 0.78× | 1.154 | 2.473 | 0.47× |

### 3.2 MessagePack vs `rmp-serde` / `rmpv` / `zerompk` 最优值

对照取三者最优（解析/生成耗时最小，吞吐最大）；`fh_data` 为自有严格适配器，对照实现直接解析到/编码自各自的通用 `Value` 表示。

| 语料 | fh_data 解析 GB/s | 最优对照解析 GB/s | 解析比 | fh_data 生成 GB/s | 最优对照生成 GB/s | 生成比 |
|---|---:|---:|---:|---:|---:|---:|
| `array_dense` | 0.622 | 0.611 | 1.02× | 0.782 | 1.605 | 0.49× |
| `config` | 0.635 | 0.721 | 0.88× | 0.692 | 1.341 | 0.52× |
| `object_dense` | 1.147 | 1.207 | 0.95× | 0.928 | 3.252 | 0.29× |
| `small_doc` | 0.400 | 0.467 | 0.86× | 0.456 | 0.436 | 1.05× |
| `string_dense` | 4.500 | 5.224 | 0.86× | 2.960 | 11.529 | 0.26× |

- 解析侧 fh_data 在数组密集语料略优（1.02×），其余 0.86–0.95×，差异主要来自零拷贝仍有逐节点构建与键唯一性校验；生成侧小文档 1.05×，大对象/长字符串语料低于偏优化的 mainstream 实现（0.26–0.52×），已记录为后续可选优化空间（当前不影响正确性与核心 FhBin 性能）。

## 4. 核心 FhBin 性能零回归

默认构建（包含 `formats` 依赖与模块）和 `--no-default-features` 核心构建均运行完整基准；PRD 6.2 / 6.3 全部通过。默认构建结果（`bench/results/latest.json`）与 `--no-default-features` 结果（`bench/results/latest_no_default.json`）对比：

| 指标 | 默认（formats） | no-default | 判定 |
|---|---:|---:|---|
| `docbuilder_new_mobjects_per_s` | 16.107 | 17.251 | 通过 |
| `docbuilder_reuse_mobjects_per_s` | 37.001 | 35.816 | 通过 |
| `docmut_construct_mobjects_per_s` | 15.993 | 16.906 | 通过 |
| `fhbin_decode_mnodes_per_s` | 276.448 | 285.68 | 通过 |
| `fhbin_encode_gbs` | 3.787 | 3.859 | 通过 |
| `key_lookup_8_ns` | 9.289 | 9.191 | 通过 |
| `key_lookup_large_indexed_ns` | 8.22 | 8.295 | 通过 |
| `scalar_get_ns` | 0.251 | 0.25 | 通过 |
| `sequential_traversal_mnodes_per_s` | 8017.951 | 8241.286 | 通过 |
| `small_array_random_access_ns` | 1.825 | 1.709 | 通过 |
| `subtree_skip_ns` | 0.283 | 0.275 | 通过 |

- 核心代码未进入格式模块调用路径；两项构建的关键指标差异处于测量波动范围内且均远高于 PRD 达标线与目标（如编码 3.79 GB/s ≥ 2.0、解码 276 M nodes/s ≥ 250、构造 15.99/37.0 M/s ≥ 15/25）。
- `check_regression.py`：默认构建回归门禁通过；EiData 既有基线对比无双向确认退化（仅记录 3 条机器波动警告）。
- 格式功能代码按 feature 隔离：`--no-default-features` 正常依赖树仅含 `fh_data` 本身（CI 已加入依赖树行数检查）。

## 5. 复现

```bash
cargo bench --bench formats_bench            # 生成 bench/results/formats_latest.json
cargo bench                                  # 核心 FhBin/访问/构造 + MessagePack 对照 + 格式基准
cargo bench --no-default-features --bench bench --bench msgpack_compare  # 核心 no-default 对照
python3 bench/check_regression.py --skip-eidata  # 仓库基准门禁（无外部 EiData 时）
```

*报告结束。*
