# 架构决策记录（ADR）索引

| 编号 | 主题 | 状态 | 说明 |
|---|---|---|---|
| [0001](0001-fhbin-v2-format.md) | FhBin v2 成为唯一格式（v1 移除） | 已采纳并实施 | 紧凑头部、短容器/短字符串/短字节/FixInt 单字节 tag、非规范 tag 拒绝；v1 不再兼容；附实际体积对照 |
| [0002](0002-decode-limits.md) | 可选解码资源限制 `DecodeLimits` | 已采纳并实施 | `decode_with_limits` / `decode_owned_with_limits`；默认不限制、不改变现有热路径 |
| [0003](0003-tracing-baseline.md) | 统一 `tracing` 故障追溯基线 | 已采纳并实施（0.3.0） | 必需 `tracing`/`getrandom`；trace 级 Span 与固定四字段、错误事件、显式 `TraceContext` 注入；无 subscriber ≤1% 开销门禁 |
| [0004](0004-refactor-0.4.md) | 0.4.0 通用文档/诊断/摘要底座重构 | 已采纳并实施（0.4.0） | SourceMap/结构化诊断、共享 TraceContext、merge/diff/patch、canonical v1、可选 schema、feature/serde 解耦、流式访问与内存核算 |

其他已决设计语义（`Dec` 精确比较、宽对象比较分配例外、`Dec` 位型保留、深度 128、错误码扩展性等）记录在 [docs/DESIGN.md](../DESIGN.md) 第 12 章与 [docs/FHBIN_SPEC.md](../FHBIN_SPEC.md)。性能优化实施记录见 [docs/OPTIMIZATION_PLAN.md](../OPTIMIZATION_PLAN.md) 第 6–9 章，基准结果与复现见 [docs/BENCHMARK_REPORT.md](../BENCHMARK_REPORT.md)。

