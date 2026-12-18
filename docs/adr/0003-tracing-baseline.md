# ADR 0003：统一 `tracing` 故障追溯基线

| 项 | 内容 |
|---|---|
| 状态 | 已采纳并实施（0.3.0） |
| 日期 | 2026-12-18 |
| 关联 | FastHIL ARCHITECTURE §8.11、REQ-OPS-011、REQ-FLT-008、AC-09、UP-07；`REMEDIATION_fh_data.md` DATA-T01～T07 |

## 背景

FastHIL 8 个独立开源基础库统一采用 `tracing = "0.1"` 作为默认基础依赖，要求无 subscriber 时 no-op、不初始化全局 subscriber、不直接写 stdout/stderr，并统一 Span/Event 命名与 `fh.trace_id`/`fh.span_id`/`fh.parent_span_id`/`fh.trace_flags` 字段。`fh_data` 此前未接入 tracing，且文档声明核心默认构建零第三方依赖。

## 决策

1. **字段口径**：Span 字段统一为
   - `fh.trace_id`：32 位小写十六进制字符串（逻辑值 u128，非零）；
   - `fh.span_id`：16 位小写十六进制字符串（逻辑值 u64，非零）；
   - `fh.parent_span_id`：16 位小写十六进制字符串，根 Span 不记录（可选）；
   - `fh.trace_flags`：u8（bit0 = sampled，默认 `0x01`）。
   与 `fh_rpc` 现有十六进制字符串口径兼容；`fh_rpc` 侧补齐 `fh.trace_flags` 由其整改项 RPC-T02 跟踪。
2. **依赖**：`tracing = "0.1"` 与 `getrandom = "0.4"` 为必需默认依赖，不通过 feature 关闭。库不依赖 `tracing-subscriber`/exporter（仅测试 dev-dependency 使用 `tracing-subscriber` 验证订阅兼容），不初始化全局 subscriber，不直接写 stdout/stderr。
3. **根 Span 与随机标识**：`getrandom::fill` 生成非零 u128 trace id 与 u64 span id（栈上缓冲，零堆分配），失败时回退为 `1` 保证字段合法。随机生成只在 `tracing::span_enabled!(Level::TRACE)` 为真时执行；无 subscriber 快速路径不会调用。
4. **父级上下文继承**：`tracing` 公共 API 不提供从任意 `Span` 读取字段的能力，因此采用两层机制：
   - 库提供 `TraceContext { trace_id, span_id, trace_flags }` 与 `with_trace_context(ctx, f)`（线程局部、RAII 恢复，无锁、无后台线程）；上层（如 `fh_rpc`/`fh_core` 调用边界）注入当前 Span 的 25 字节 trace context；子 Span 继承 `trace_id`/`trace_flags` 并设置 `parent_span_id = ctx.span_id`。
   - `fh_data` 自身 Span 作用域期间维护当前上下文，嵌套调用自动继承。
   - 若没有可继承上下文，则生成新的根 trace 标识且不设置 `fh.parent_span_id`。Span 仍以 `tracing::span!` 的默认上下文父级参与 tracing 自身的父子关系。
5. **Span 命名与级别**：仅使用 `trace` 级；名称为 `fh_data.decode`、`fh_data.encode`、`fh_data.from_json`、`fh_data.to_json`、`fh_data.from_toml`、`fh_data.to_toml`、`fh_data.from_msgpack`、`fh_data.to_msgpack`，字段仅使用固定四项（栈上十六进制缓冲 + 借用字段，热路径零堆分配）。
6. **错误事件**：解码/编码/格式解析与序列化错误在返回前于当前 Span 内输出 `tracing` 事件：`target = "fh_data"`，消息 `"fh_data.error"`，字段 `code`（`ErrorCode::name()` 静态字符串）、`pos`（可选 u64）、`operation`、`format`（`fhbin`/`json`/`toml`/`msgpack`）、`bytes`（可选 usize）。输入/格式/限制类错误为 `warn`，内部结构/长度/I/O 类错误（`InvalidStructure`、`LengthOverflow`、`InvalidOperation`）为 `error`。事件构造在 `#[cold] #[inline(never)]` 路径中，无格式化字符串分配；`Result<_, Error>` 语义不变。
7. **快速路径与性能**：入口先检查 `tracing::span_enabled!(Level::TRACE)`，未启用时直接返回 `None` 并跳过字段构造/随机数；错误事件仅在 `Err` 分支调用冷路径。无 subscriber 的实测额外开销见 `bench/results/tracing_overhead.json`（全部 ≤0.13%，远低于 1% 门槛，分配次数/字节与基线一致）。
8. **默认依赖声明调整**：`default-features = false` 时仍包含强制 `tracing`/`getrandom` 及其轻量传递依赖（`tracing-core`、`pin-project-lite`、`once_cell` 等），不再声明“核心零第三方依赖”；格式与 `serde` 依赖仍可完全裁剪。

## 影响

- 新公开 API：`TraceContext`、`TraceContext::new`、`with_trace_context`；已纳入 `api/fh_data.api` 快照并需在次版本变更记录中说明。
- 错误码、位置、格式化结果、FhBin 字节输出与格式映射不变；无订阅者时不输出日志、不初始化全局状态。
- 性能门禁：`bench/tracing_overhead.py` 生成报告，`bench/check_regression.py` 校验 `<=1%` 与无新增分配；核心与格式基准门禁继续生效。
