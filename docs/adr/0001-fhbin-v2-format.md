# ADR 0001：FhBin v2 成为唯一格式（v1 移除）

- 状态：**已采纳并实施**（2026-12-16；PRD 同步修订，v1 不再兼容）
- 相关文档：[docs/FHBIN_SPEC.md](../FHBIN_SPEC.md)、[docs/PRD.md](../PRD.md)、[docs/BENCHMARK_REPORT.md](../BENCHMARK_REPORT.md)、[docs/OPTIMIZATION_PLAN.md](../OPTIMIZATION_PLAN.md)、[docs/ERROR_CODES.md](../ERROR_CODES.md)

## 背景

v1 采用 24 字节固定头部和统一 `tag(1B) + varint/payload` 编码，稳定性和确定性已通过所有测试，但部分语料的载荷体积明显大于 MessagePack 最优实现（升级前数据）：

| 语料 | v1 payload | MessagePack 最优 payload | 载荷比 | 体积偏大原因 |
|---|---:|---:|---:|---|
| `deep_nested` | 233 B | 107 B | 2.178× | 100 层容器每层 `tag+child_count` 占 2B；24B 固定头 |
| `numeric_dense` | 2092 B | 1958 B | 1.068× | 小整数统一 `tag(0x03)+zigzag varint`（最小 2B） |
| `small_doc` | 74 B | 46 B | 1.609× | 24B 固定头部；短文本/小整数固定双字节开销 |
| `repeated_keys` | 6631 B | 24519 B | 0.270× | 字典压缩已显著领先 |
| `typical_config` | 13791 B | 16875 B | 0.817× | — |

## 决策

按产品决定，升级后 **FhBin 只保留 version 2，不再考虑 v1 兼容**；旧 version 1 及未知版本一律返回 `UnsupportedVersion`。本决定同步修订 PRD、DESIGN、FHBIN_SPEC、README、ERROR_CODES，并更新全部 golden 向量与测试。

## 实施的 v2 格式

- **紧凑头部**：magic `"FHB2"` + version `2` + flags + `node_len u32`；`KEY_DICT` 置位时追加 `dict_len u32`，`EXTRA` 置位时追加 `extra_len u32`。规范头部 10 字节（无字典/附加段）或 14 字节（带字典），无 `reserved`/`total_len` 字段，区段和必须等于输入长度。
- **单字节短 tag**：
  - FixInt `0x49..=0xE8` 覆盖 `-32..=127`；范围外 `0x03 + zigzag varint`。
  - 短 Text `0x09..=0x18`（len 0..15）、短 Bin `0x19..=0x28`（len 0..15）；长形式 `0x05/0x06 + varint` 要求 len>15。
  - 短 Array `0x29..=0x38`、短 Object `0x39..=0x48`（count 0..15）；长形式 `0x07/0x08 + varint` 要求 count>15。
  - `0x00..=0x08` 其余语义与 v1 一致（Null/Bool/Dec/长容器/长字节），`0xE9..=0xFF` 保留非法。
- **规范化**：同一逻辑值只有一种合法 tag 形式；解码器拒绝 `0x03` 编码 fixint 值、长形式 len/count<=15 等非规范输入（`InvalidStructure`）。
- **键字典**：保持确定性采样规则（节点数≥128 时采样前 48 个成员键 FNV-1a 哈希，有重复启用，条目首次出现顺序）；成员 `keyref` 与字典段布局同 v1。
- **附加段**：解码器继续按 flags 长度跳过不透明附加段；规范编码器不产生附加段。
- **不变约束**：纯安全 Rust、小端、确定性输出、深度≤128、单文档≤4 GiB、Dec 位型逐位往返、Text 惰性 UTF-8、零拷贝解码与 ≤4 次分配预算沿用 v1。

## 实际体积效果（升级后实测）

| 语料 | v1 | v2 | MessagePack 最优 | v2 载荷比 |
|---|---:|---:|---:|---:|
| `deep_nested` | 233 B | **117 B** | 107 B | **1.093×**（原 2.178×） |
| `numeric_dense` | 2092 B | 2020 B | 1958 B | **1.032×**（原 1.068×） |
| `small_doc` | 74 B | **56 B** | 46 B | **1.217×**（原 1.609×） |
| `repeated_keys` | 6631 B | **5829 B** | 24519 B | **0.238×**（压缩 76.2%） |
| `typical_config` | 13791 B | **12789 B** | 16875 B | **0.758×** |
| `string_dense` | 34021 B | 34007 B | 33997 B | 1.000× |
| `wide_object` | 31707 B | 31501 B | 31363 B | 1.004× |
| `small.json`（EiData） | 147 B | **123 B** | — | 比 EiBin 小 23.1% |
| `config_1m`（EiData） | 565 KB | **513 KB** | — | 比 EiBin 小 11.3% |
| `large_8m`/`large_64m` | — | 小约 11% | — | 比 EiBin 小 11% |

v2 未采用 `Dec` 有损/半精度编码，保持位型逐位往返语义。

## 迁移与兼容

- 旧 v1 文档不再能由新版解码（返回 `UnsupportedVersion`）；需要迁移时由持有旧版 `fh_data 0.1.0` 的工具先解码再以新版重新编码。
- 已有 `tests/golden.rs` 更新为 v2 内联/字典 golden 向量；v2 字节布局冻结，由 [docs/FHBIN_SPEC.md](../FHBIN_SPEC.md) 作为唯一事实源。

## 验收

- 往返/确定性/零拷贝/字典自适应/畸形输入/非规范 tag 拒绝/深度边界测试全部通过；
- PRD 6.2/6.3 全部达标线与目标通过；EiData 宽对象/字符串/数值/大规模编解码与体积显著改善（详见 `docs/BENCHMARK_REPORT.md`）。
