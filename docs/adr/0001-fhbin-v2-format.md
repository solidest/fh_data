# ADR 0001：FhBin v2 体积优化格式评审

- 状态：已评审，暂缓实施（不改变 v1 编码/解码行为）
- 日期：2026-12-16
- 相关文档：[docs/FHBIN_SPEC.md](../FHBIN_SPEC.md)、[docs/PRD.md](../PRD.md)、[docs/BENCHMARK_REPORT.md](../BENCHMARK_REPORT.md)、[docs/OPTIMIZATION_PLAN.md](../OPTIMIZATION_PLAN.md)

## 背景

FhBin v1 采用统一 `tag(1B) + varint/payload` 编码与 24 字节固定头部。优化后编解码吞吐与 EiData/MessagePack 已达到或超过目标，但部分语料的载荷体积仍大于 MessagePack 最优实现：

| 语料 | FhBin v1 payload | MessagePack 最优 payload | 载荷比 | 体积偏大原因 |
|---|---:|---:|---:|---|
| `deep_nested` | 233 B | 107 B | 2.178× | 100 层嵌套数组每层 `tag+child_count` 占 2B（fixarray 可 1B）；含 24B 固定头 |
| `numeric_dense` | 2092 B | 1958 B | 1.068× | 小整数统一 `tag(0x03)+zigzag varint`，最小 2B（fixint 可 1B）；Dec 固定 9B（无法无损压缩） |
| `small_doc` | 74 B | 46 B | 1.609× | 24B 固定头部；内联短键带 `len` 字节；固定 tag/len 头 |
| `string_dense` | 34021 B | 33997 B | 1.001× | 基本持平 |
| `wide_object` | 31707 B | 31363 B | 1.011× | 内联长键 + tag 开销略高 |
| `repeated_keys` | 6631 B | 24519 B | 0.270× | 字典压缩已显著领先 |

## 候选设计（仅原型评估，未落代码）

1. **短容器 tag 合并**：对 `child_count <= 15` 的 Array/Object 使用单字节 `1010cccc`/`1011cccc` 形式（保留 array/object 区分），替代 v1 的 `tag + varint` 两字节。
   - 收益：`deep_nested` 每层省 1B，100 层省 100B（233→约133B，对 MessagePack 2.18×→约1.24×）。
2. **小整数内联变体**：`value` 在 `-32..=127` 等范围使用单字节 tag 内嵌值（类似 fixint 思想），其余整数仍用现有最短 varint。
   - 收益：`numeric_dense` 中约 1/3 整数可省 1B；结合短容器与头部压缩后 2092→约1980–2000B（约1.01–1.02× MessagePack）；`deep_nested` 叶节点再省 1B。
3. **头部压缩**：头部字段改用最短 varint 并仅在对应段非空时写长度，保留版本/标志/魔数必要字段；预计 24B→约8–12B。
   - 收益：`small_doc` 74→约50B（1.61×→约1.09×）；大文档相对收益很小。
4. **短字符串/短键长度内嵌**：将短文本/键的长度并入 tag/键前缀；需评估与字典段、零拷贝偏移语义和校验复杂度；`small_doc` 可再省数字节，`strings`/`wide` 收益有限。
5. **不采用的方向**：对 `Dec` 做有损/半精度编码（违反位型逐位往返与精确语义）；把字典/排序/通用压缩放进 v1（确定性与单遍布局更复杂，且 v1 字典已覆盖重复键）。

## 体积原型估算汇总

| 语料 | v1 | v2 估算（短容器+小整数+紧凑头） | 说明 |
|---|---:|---:|---|
| `deep_nested` | 233 B | ~130–134 B | 短容器与 fixint 均可叠加 |
| `numeric_dense` | 2092 B | ~1980–2000 B | Dec 保持 9B 无损 |
| `small_doc` | 74 B | ~48–52 B | 头部与短键/短字符串收益为主 |
| 其他语料 | — | 持平或小幅下降 | 大文档头占比低，收益主要来自短容器/小整数 |

> 上述为基于语料结构的估算，不是已实现格式的实测值；若立项需实现原型并按 `bench/msgpack_compare` 与 `bench/eidata_compare` 重新测量。

## 风险与成本

- PRD v2.0 规定 FhBin 为单一确定格式、仅当前版本、不做跨版本兼容解析；引入 v2 需要同步修订 PRD、README、DESIGN 与 FHBIN_SPEC，明确是否保留 v1 解码/迁移或直接切换，影响既有 golden vectors、基准基线与下游用户。
- 短容器 tag 需要重新划分 tag 空间（当前 `0x00..=0x08`），并更新头部校验、字典采样和错误码位置规则；解码器仍需保持单遍、零拷贝、纯安全、确定性。
- 小整数内联变体需定义精确范围与编码表，保证唯一规范表示（同一整数只有一种编码）；需新增畸形/非规范输入拒绝对抗测试。
- 体积收益集中在少数合成语料，吞吐优化与内存分配目标已达成；v1 在重复键压缩上已领先 73%。

## 决策

**暂缓实施 v2**：保持 FhBin version 1 字节布局与所有现有基准/测试不变；本 ADR 作为未来评审基线。触发重新评估的条件：PRD 修订允许版本递增或迁移策略明确，或真实业务语料因 v1 载荷体积造成显著存储/带宽成本。届时按以下验收推进：

1. 先实现独立 `v2` 编码/解码原型与体积/吞吐对照（不替换 v1 默认路径）；
2. 补充规范章节与 canonical 校验（非最短/非法 tag/尾随/重复键/边界）；
3. golden vectors 与 v1 回归全部通过后，再评审是否切换默认版本。
