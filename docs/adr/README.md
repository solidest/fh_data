# 架构决策记录（ADR）索引

| 编号 | 主题 | 状态 | 说明 |
|---|---|---|---|
| [0001](0001-fhbin-v2-format.md) | FhBin v2 体积优化格式评审 | 已评审，暂缓实施 | 小整数/短容器/紧凑头部等候选及体积估算；保持 v1 字节输出不变，等待 PRD 允许版本演进后另行立项 |

其他已决设计语义（`Dec` 精确比较、宽对象比较分配例外、`Dec` 位型保留、深度 128、错误码扩展性等）记录在 [docs/DESIGN.md](../DESIGN.md) 第 12 章与 [docs/FHBIN_SPEC.md](../FHBIN_SPEC.md)。性能优化实施记录见 [docs/OPTIMIZATION_PLAN.md](../OPTIMIZATION_PLAN.md) 第 6、7 章，基准结果与复现见 [docs/BENCHMARK_REPORT.md](../BENCHMARK_REPORT.md)。
