# fh_data 格式适配基准报告（JSON / TOML / MessagePack）

| 项 | 内容 |
|---|---|
| 报告日期 | 2026-12-18 |
| 被测版本 | `fh_data` 0.4.4（默认 `formats`，不含 `serde`；TOML 解析器 `toml_edit` 0.22.27） |
| 对照实现 | `serde_json 1.0.157`；`rmp-serde 1.3.1` / `rmpv 1.3.1` / `zerompk 0.8.0`（取最优）；`toml` 0.8.23 已移出库依赖 |
| 机器 / 工具链 | Apple M5 Max / macOS (aarch64)；rustc 1.95.0 (59807616e 2026-04-14)；单线程；release `lto="thin"`、`codegen-units=1` |
| 方法 | 固定语料；7 次测量取中位数；吞吐按序列化字节/耗时；全局分配器计单次调用分配次数/字节；与核心基准隔离 |
| 数据来源 | `bench/results/formats_latest.json`（基线 `formats_baseline.json`；门禁 `check_regression.py`）；核心 `latest.json`；重构 `refactor_latest.json` |
| 基准程序 | `benches/formats_bench.rs`（`cargo bench --bench formats_bench`） |

> 0.4.4 修复 DocMut 深度、字典/JSON/TOML 资源限制、点号内联表 span、diff 无损字节、重复键校验与 schema 转义，不影响格式解析/生成语义；本表由 0.4.4 重新生成的 `formats_latest.json` 汇总（0.4.1 仅修复诊断/源位置/pointer/宽对象性能与 schema 输出）。0.4.0 起 `formats` 不传递启用 `serde`，`toml` 仅使用 `toml_edit` 的 `parse`/`unbounded` 特性。

## 1. 固定语料

| 语料 | 内容 | 输入字节 (JSON / TOML / MsgPack) | 节点数 |
|---|---|---:|---:|
| `array_dense` | single array of 2000 integers | 10695 / 12693 / 5933 | 2002 |
| `config` | nested config with sub-tables and 12-element array of objects | 953 / 1088 / 739 | 77 |
| `object_dense` | single object with 500 ordered members | 11629 / 11628 / 9655 | 501 |
| `small_doc` | 3-member object with scalar and small array values | 72 / 72 / 53 | 8 |
| `string_dense` | array of 100 medium strings with unicode and escapes | 8211 / 8309 / 7910 | 102 |

每个语料由同一内存文档生成三种格式，解析结果与源文档做等值断言；FNV-1a 校验和记录于 `formats_latest.json`。

## 2. fh_data 适配器结果（0.4.4）

### JSON

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 10695 | 0.715 / 14957 / 11 / 65536 | 0.841 / 12724 / 1 / 16054 |
| `config` | 953 | 0.643 / 1482 / 10 / 4992 | 0.430 / 2216 / 1 / 1113 |
| `object_dense` | 11629 | 1.179 / 9867 / 16 / 32640 | 0.751 / 15489 / 2 / 20562 |
| `small_doc` | 72 | 0.278 / 259 / 3 / 256 | 0.348 / 207 / 1 / 128 |
| `string_dense` | 8211 | 1.757 / 4674 / 16 / 20541 | 1.116 / 7358 / 1 / 8553 |

### TOML

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 12693 | 0.031 / 403879 / 8804 / 1416746 | 0.589 / 21563 / 12 / 32760 |
| `config` | 1088 | 0.051 / 21261 / 405 / 108829 | 0.437 / 2489 / 9 / 3247 |
| `object_dense` | 11628 | 0.080 / 145591 / 2164 / 1021750 | 0.715 / 16257 / 13 / 49142 |
| `small_doc` | 72 | 0.036 / 1980 / 32 / 7980 | 0.275 / 262 / 5 / 248 |
| `string_dense` | 8309 | 0.326 / 25512 / 427 / 85573 | 0.741 / 11216 / 10 / 18639 |

### MessagePack

| 语料 | 输入字节 | 解析：GB/s / ns / 分配次数 / 分配字节 | 生成：GB/s / ns / 分配次数 / 分配字节 |
|---|---:|---:|---:|
| `array_dense` | 5933 | 0.622 / 9531 / 11 / 65536 | 0.791 / 7498 / 1 / 8046 |
| `config` | 739 | 0.653 / 1132 / 10 / 4992 | 0.707 / 1046 / 1 / 805 |
| `object_dense` | 9655 | 1.134 / 8513 / 16 / 32640 | 0.930 / 10386 / 2 / 18558 |
| `small_doc` | 53 | 0.414 / 128 / 3 / 256 | 0.480 / 110 / 1 / 96 |
| `string_dense` | 7910 | 4.663 / 1696 / 7 / 4096 | 2.949 / 2682 / 1 / 8145 |

观察：

- JSON 解析 0.278–1.757 GB/s、生成 0.348–1.116 GB/s；解析分配 3–16 次，生成 1–2 次；`string_dense` 解析快于 `serde_json`，生成侧仍慢于其优化写出路径。
- TOML 解析 0.031–0.326 GB/s、生成 0.275–0.741 GB/s；`toml_edit` 解析分配较 0.2.0 `toml` 0.8 基线下降；按方案定位为基线记录，不作为核心性能达标线。
- MessagePack 解析 0.414–4.663 GB/s（零拷贝借用），生成 0.480–2.949 GB/s；生成 1–2 次分配。
- 所有格式输出确定；JSON/MessagePack 零拷贝与 owned 无复制测试锁定；`*_with_source` 仅在显式请求时记录 span，普通解析零额外分配。

## 3. 与主流同类实现对照

### 3.1 JSON vs `serde_json`

| 语料 | fh_data 解析 GB/s | serde_json 解析 GB/s | 解析比 | fh_data 生成 GB/s | serde_json 生成 GB/s | 生成比 |
|---|---:|---:|---:|---:|---:|---:|
| `array_dense` | 0.715 | 0.663 | 1.08× | 0.841 | 1.288 | 0.65× |
| `config` | 0.643 | 0.420 | 1.53× | 0.430 | 1.122 | 0.38× |
| `object_dense` | 1.179 | 0.291 | 4.05× | 0.751 | 1.789 | 0.42× |
| `small_doc` | 0.278 | 0.319 | 0.87× | 0.348 | 1.151 | 0.30× |
| `string_dense` | 1.757 | 2.248 | 0.78× | 1.116 | 2.123 | 0.53× |

### 3.2 MessagePack vs `rmp-serde` / `rmpv` / `zerompk` 最优值

| 语料 | fh_data 解析 GB/s | 最优对照解析 GB/s | 解析比 | fh_data 生成 GB/s | 最优对照生成 GB/s | 生成比 |
|---|---:|---:|---:|---:|---:|---:|
| `array_dense` | 0.622 | 0.598 | 1.04× | 0.791 | 1.609 | 0.49× |
| `config` | 0.653 | 0.719 | 0.91× | 0.707 | 1.388 | 0.51× |
| `object_dense` | 1.134 | 1.166 | 0.97× | 0.930 | 3.196 | 0.29× |
| `small_doc` | 0.414 | 0.470 | 0.88× | 0.480 | 0.469 | 1.02× |
| `string_dense` | 4.663 | 5.157 | 0.90× | 2.949 | 11.756 | 0.25× |

对照实现直接解析到/编码自各自通用 `Value` 表示；单次本机运行参考值，门禁校验固定语料/吞吐下限/分配容差。

## 4. 依赖裁剪与门禁

- `formats` 依赖闭包 0.3.0 的 38 行 → 0.4.0 的 20 行（移出 `serde`/`serde_json`/`rmp-serde`/`toml`）；0.4.1 保持；`json`/`msgpack`/`schema` 零第三方依赖，`toml` 仅 `toml_edit` 解析特性。
- 0.4.4 `cargo bench --bench formats_bench`、`refactor_bench`、`python3 bench/check_regression.py --skip-eidata` 全部通过（含宽对象 diff/merge 基准与 tracing ≤1% 门禁）。

## 5. 复现
```bash
cargo bench --bench formats_bench
cargo bench --bench refactor_bench
cargo bench
python3 bench/tracing_overhead.py
python3 bench/check_regression.py --skip-eidata
```

*报告结束。*
