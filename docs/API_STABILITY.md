# 公共 API 稳定性与快照锁定

本文件记录 `fh_data` 公共 API 的快照机制与冻结策略，对应 FastHIL 依赖基线
`docs/DEPENDENCY_BASELINE.md` 的 UP-03（公共 API 快照与版本冻结）。

## 1. 公共 API 快照

- 快照文件：[`api/fh_data.api`](../api/fh_data.api)，由 `scripts/api_snapshot.py`
  通过 rustdoc JSON 生成，按条目排序，只记录公共条目名称、类型、签名、字段/变体与
  重导出，不包含文档文本与源码位置。
- 生成 / 更新：

  ```bash
  python3 scripts/api_snapshot.py --update
  ```

- 校验（CI 门禁，`ci.yml` 的 `test` job）：

  ```bash
  python3 scripts/api_snapshot.py
  ```

  当公共 API 与快照不一致时返回非零退出码并列出增删条目。任何公共 API 变更
  必须与 `api/fh_data.api` 更新在同一提交中合入，并在 `CHANGELOG.md` 说明。

## 2. API 冻结策略

1. **快照即契约**：`api/fh_data.api` 是与下游（FastHIL 及各消费方）共享的公共 API
   基线；下游可按 pin commit 对应快照做契约比对。
2. **发布前冻结**：每个版本发布（打 tag）前须确认快照已更新并通过 CI；发布后的
   tag 对应快照不再修改。
3. **语义化版本**：1.0 之前，破坏性公共 API 变更须递增次版本号并在
   `CHANGELOG.md` 的 `Changed` / `Removed` 中明确列出；1.0 起遵循 SemVer
   （破坏性变更仅进入主版本）。
4. **下一版本目标**：0.3.0 起将公共 API 视为冻结基线（0.3.0 已引入 tracing 基线公开项），新增能力以兼容方式追加，破坏性变更需走 ADR/评审流程并同步更新
   下游依赖基线（`DEPENDENCY_BASELINE.md` / `dependencies.lock.toml`）。
5. **不跟踪 `Cargo.lock`**：库本身不提交 `Cargo.lock`（作为库基线约定），传递依赖
   由消费方 workspace 的锁文件固化（见 UP-03）。

## 3. 0.3.0 公共 API 变更（tracing 基线）

- 新增公开项：`TraceContext { trace_id: u128, span_id: u64, trace_flags: u8 }`、`TraceContext::new`、`with_trace_context`。
- 无删除或签名修改；`Doc`/`Error`/FhBin/格式 API 保持兼容。
- 默认依赖新增 `tracing = "0.1"`、`getrandom = "0.4"`（必需基础依赖，不通过 feature 关闭）；`default-features = false` 仍可裁剪格式与 `serde` 依赖。
- 公共 API 快照已随 0.3.0 重新生成，详见 `api/fh_data.api` 与 `CHANGELOG.md`。

## 4. 变更检查清单

- [ ] `python3 scripts/api_snapshot.py --update` 更新 `api/fh_data.api`
- [ ] `python3 scripts/api_snapshot.py` 通过
- [ ] 公共 API 变更已在 `CHANGELOG.md` 记录
- [ ] 破坏性变更已更新版本号 / ADR，并通知下游更新 pin 与基线哈希
