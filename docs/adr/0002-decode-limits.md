# ADR 0002：可选解码资源限制 `DecodeLimits`

- 状态：已采纳并实施（2026-12-16）
- 相关文档：[docs/DESIGN.md](../DESIGN.md)、[docs/ERROR_CODES.md](../ERROR_CODES.md)、[docs/PRD.md](../PRD.md)

## 背景

解码器默认按输入大小与已观测字节/条目比估算容量，并对根预分配设置了输入边界与 8M 条目上限；普通 `decode`/`decode_owned` 保持零额外分支的最快路径。对于处理不受信任输入、共享进程或严格内存配额的服务，调用方可能希望按节点数、键数或分配字节数主动拒绝过大文档，而不改变默认 API 行为和性能。

## 决策

新增公开类型与入口（不改变现有 `decode`/`decode_owned` 语义与热路径）：

```rust
pub struct DecodeLimits {
    pub max_nodes: usize,       // 节点表项上限（含根）
    pub max_keys: usize,        // 键表项上限（含字典条目/内联键）
    pub max_alloc_bytes: usize; // nodes + keys + 宽对象校验 scratch 的峰值逻辑容量上限
}

impl DecodeLimits {
    pub const fn unlimited() -> Self; // 三项均为 usize::MAX
}

pub fn decode_with_limits(input: &[u8], limits: DecodeLimits) -> Result<Doc<'_>>;
pub fn decode_owned_with_limits(input: Vec<u8>, limits: DecodeLimits) -> Result<Doc<'static>>;
```

## 语义与实现要点

1. **默认不限制**：`decode`/`decode_owned` 等价于 `decode_with_limits(..., DecodeLimits::unlimited())`，走原有快速路径；`max_*=usize::MAX` 视为无条件。
2. **严格预检查**：所有解码循环按 `max_nodes`/`max_keys` 在 push 前拒绝超限（`LimitExceeded`）；表增长前计算新容量与另一张表的容量之和，配合 `max_alloc_bytes` 决定是否允许分配，超出即返回 `LimitExceeded`，不会先超量分配再报错。
3. **初始容量夹取**：初始 `nodes`/`keys` 容量被夹取到对应上限，避免因合法大文档头部/估算触发超出调用方预算的 `Vec::with_capacity`。
4. **宽对象校验 scratch**：根键表直查、根宽对象与通用宽对象校验的槽位表在分配/扩容前检查剩余预算（`max_alloc_bytes - nodes.capacity()*16 - keys.capacity()*8`），超限返回 `LimitExceeded`。
5. **小根快路径**：带有限制解码时走通用路径，确保预算检查覆盖所有解析阶段；无限制解码仍使用栈上快路径。
6. **错误**：任何限制超限统一返回 `ErrorCode::LimitExceeded`（可带位置）；畸形输入仍返回其对应错误码，不 panic、不返回部分文档。
7. **限制的边界**：`max_alloc_bytes` 计量的是解码器持有的逻辑容量（`Vec` 容量×元素大小 + scratch），不包含全局分配器自身元数据/对齐以及输入缓冲本身；其目的是资源配额与 DoS 防护，不替代操作系统/分配器级内存上限。调用方若需要更粗粒度的输入大小限制，可直接检查 `input.len()`。

## 测试

`tests/limits.rs` 覆盖：无限制等价性、节点数边界、键数边界、分配字节预算、宽对象 scratch 预算，以及畸形巨大根子节点数在小预算下的快速拒绝。

## 影响

- 新增 API 为纯增量，不影响现有调用方与基准默认路径；`decode_with_limits` 的有限制路径可执行额外边界检查，性能非默认热路径目标。
- 文档同步：README/DESIGN/ERROR_CODES 记录 API 与错误码。
