# fh_data 格式支持升级方案

| 项 | 内容 |
|---|---|
| 文档名称 | fh_data 外部格式支持升级方案（JSON / TOML / MessagePack） |
| 版本 | v1.0 |
| 日期 | 2026-12-16 |
| 状态 | 已实施（v0.2.0；v0.4.0 迁移 TOML 解析器并与 `serde` 解耦，见 §11） |
| 对应需求 | `docs/PRD.md` v2.3 |
| 对应设计 | `docs/DESIGN.md` v1.3 |
| 升级目标 | 在不影响核心 FhBin 性能的前提下，使默认构建包含 JSON、TOML、MessagePack 三类格式支持 API（已于 0.2.0 实施完成：`default = ["formats"]`） |

---

## 1. 背景与目标

当前 `fh_data` 核心能力围绕 FhBin 二进制格式、扁平 DOM 访问、编辑与高性能构造构建。实际使用中还需要与常见数据格式互通：

- 配置读取与输出需要 JSON / TOML；
- 服务接口、日志与消息传递常使用 JSON；
- 二进制协议、跨语言消息常见 MessagePack。

本次升级目标：

1. 默认构建必须包含 JSON、TOML、MessagePack 三种格式的**支持 API**，覆盖解析（导入为 `Doc`）与生成（从 `Doc` 编码）两个方向。
2. 三种格式能力通过 Cargo feature 提供并纳入默认 feature（`default = ["formats"]`）；仍支持通过 `default-features = false` 关闭默认 feature，此时仅保留必需 `tracing`/`getrandom` 基线依赖且核心 FhBin 性能不受影响。
3. API 统一遵循 `fh_data` 既有值模型、错误模型、所有权语义与安全约束。
4. 明确格式映射、边界行为与性能定位，并给出可执行的阶段性实施方案。

---

## 2. 升级原则

1. **核心稳定优先**：不修改 FhBin 格式、现有公开 API 与默认特性行为；新增格式能力为增量特性。
2. **默认启用与可裁剪**：格式能力纳入默认构建（`default = ["formats"]`），同时保留独立 feature 开关，可通过 `default-features = false` 裁剪掉格式依赖。
3. **接口统一**：三种格式采用一致的命名、所有权与错误返回风格，降低学习与集成成本。
4. **语义显式**：格式间能力差异（如 TOML 无空值、JSON 无字节串）通过明确错误或文档化映射处理，不静默丢失数据。
5. **安全与健壮性一致**：格式解析器同样要求任意输入不 panic、不越界、超限返回错误；深度上限 128、文档上限 4 GiB 对三种格式生效。
6. **性能分级**：
   - 核心 FhBin 性能指标（PRD 6.2）不因新增格式能力退化；
   - JSON 与 MessagePack 优先支持零拷贝解析路径，并按阶段优化；
   - TOML 以正确性与易用性为主，性能基线记录但不纳入核心必达指标。

---

## 3. 升级范围

### 3.1 包含

- Cargo feature：`json`、`toml`、`msgpack` 与聚合 `formats`。
- 三种格式的导入/导出 API（借用输入与自有输入形式）。
- 格式值映射规则、错误类别与边界校验。
- 与现有 `serde` feature 的关系与共存策略。
- 测试矩阵、基准计划、文档与验收标准更新。

### 3.2 不包含

- 不承诺 FhBin 与上述格式的线格式字节兼容（仅语义转换）。
- 不实现 YAML、XML、自定义业务协议等其他格式。
- 保持核心可裁剪为无第三方依赖：默认构建包含格式依赖，但 `default-features = false` 时核心构建不得引入格式依赖。
- 首期不要求 TOML 零拷贝。
- 不扩展 `Doc` 值模型新增日期/时间等特殊类型（没有对应表示的值采用文档化映射或返回错误）。

---

## 4. Feature 与依赖策略

### 4.1 Feature 设计

| Feature | 依赖关系 | 提供能力 | 说明 |
|---|---|---|---|
| 默认（`default = ["formats"]`） | `formats` | FhBin / 访问 / 编辑 / 构造 + 三类格式 API | 默认构建包含三类格式支持（0.4.0 起不隐含 `serde`） |
| `serde` | `dep:serde` | 通用 `Serialize` / `Deserialize` | 0.4.0 起显式启用，独立于格式 feature |
| `json` | 无 | JSON API + `*_with_source` | 自有严格解析/写出 |
| `toml` | `dep:toml_edit`（`parse`,`unbounded`） | TOML API + `*_with_source` | 无 `serde`/`toml` 传递依赖 |
| `msgpack` | 无 | MessagePack API | 自有严格解析/写出 |
| `formats` | `json` + `toml` + `msgpack` | 全部格式 API | 聚合便利 feature（不隐含 `serde`/`schema`） |
| `schema` | 无 | 轻量 Schema 批量校验（可选） | 默认关闭；见 ADR 0004 §2.6 |

说明：

- 0.4.0 已落地解耦：JSON/MessagePack/TOML 解析写出由自有适配实现承担；TOML 仅使用 `toml_edit` 的 `parse`/`unbounded` 特性获取语法树与源 span，不引入 `toml`/`serde` 传递依赖。
- 格式 feature 默认启用（`default = ["formats"]`）；通过 `default-features = false` 可关闭全部格式 feature，此时仅保留必需的 `tracing`/`getrandom` 基线依赖，无额外格式/serde/schema 依赖。
- 格式依赖进入默认构建但必须隔离在格式模块内，不得进入核心 FhBin/访问/构造热路径。
- 依赖闭包（`cargo tree --no-default-features --features formats -e normal`）由 0.3.0 的 38 行降至 0.4.0 的 20 行（含根与 proc-macro 重复行），详见 `docs/REFACTOR_REPORT.md` §3.3。

### 4.2 与 `serde` 的关系

- 三种格式 API 面向直接使用 `Doc` 的场景，提供稳定的专用接口。
- 通用 `serde` feature 继续用于与自定义 serde 类型、其他序列化框架的集成；两种路径共享同一套值映射规则与错误约定。
- 0.4.0 起格式 feature 不再依赖 `serde`；`serde` 单独启用时不隐含任何格式依赖，格式与 serde 组合使用需显式同时启用（如 `features = ["formats", "serde"]`）。

---

## 5. API 设计

### 5.1 统一约定

- 所有解析接口返回 `Result<Doc<'_>, Error>` 或 `Result<Doc<'static>, Error>`；所有生成接口返回 `Result<String/Vec<u8>/() , Error>`。
- 解析入口同时考虑借用输入（`&str` / `&[u8]`）与自有输入（`String` / `Vec<u8>`）；支持零拷贝的格式在阶段 2 实现借用缓冲引用。
- 生成接口提供返回 `String` / `Vec<u8>` 的便捷形式，以及写入 `io::Write` 的流式形式。
- 所有接口受嵌套深度 ≤ 128、单文档 ≤ 4 GiB 约束；超限返回对应错误。
- 格式 API 为同步、无全局状态、输出确定。

### 5.2 JSON API（`feature = "json"`）

```rust
impl<'a> Doc<'a> {
    pub fn from_json(src: &'a str) -> Result<Doc<'a>, Error>;
    pub fn from_json_slice(src: &'a [u8]) -> Result<Doc<'a>, Error>;
    pub fn from_json_owned(src: String) -> Result<Doc<'static>, Error>;
}

impl Doc<'_> {
    pub fn to_json_string(&self) -> Result<String, Error>;
    pub fn to_json_vec(&self) -> Result<Vec<u8>, Error>;
    pub fn write_json(&self, out: &mut impl std::io::Write) -> Result<(), Error>;
}
```

要求：

1. 默认按 RFC 8259 严格解析：拒绝注释、尾逗号、单引号、非有限数字字面量、未转义控制字符；对象重复键返回 `DuplicateKey`。
2. JSON 字符串与对象键在无转义/无复制条件下可零拷贝引用输入缓冲；转义解码结果写入内部 `aux` 缓冲。
3. 输入必须是合法 UTF-8；`from_json_slice` 校验失败返回 `InvalidUtf8`。
4. 整数超出 `i64` 范围返回 `ParseIntOverflow`；小数/指数解析为 `Dec`，非有限结果（溢出或精度丢失导致）返回 `NumberOutOfRange`。
5. 输出默认紧凑、确定性；`Bin` 无 JSON 表示，输出 `Bin` 返回 `UnsupportedValue`；`Dec` 非有限值输出返回 `UnsupportedValue`。
6. `Text` 含非法 UTF-8 时输出返回 `InvalidUtf8`；语法错误返回 `InvalidSyntax`，重复键返回 `DuplicateKey`。

### 5.3 TOML API（`feature = "toml"`）

```rust
impl Doc<'static> {
    pub fn from_toml(src: &str) -> Result<Doc<'static>, Error>;
}

impl Doc<'_> {
    pub fn to_toml_string(&self) -> Result<String, Error>;
}
```

要求：

1. TOML 文档根必须是表，解析后根节点为 `Object`；空 TOML 文档解析为空 `Object`。
2. 写出时根不是 `Object` 返回 `UnsupportedType`。
3. TOML 不支持空值：解析不会产生 `Null`；写出遇到 `Null` 返回 `UnsupportedValue`。
4. 字符串、整数（i64 范围）、浮点、布尔、数组、表（嵌套 `Object`）正常映射；`Array` 中的 `Object` 使用 TOML 表数组语法表达。
5. 浮点支持 TOML 的 `nan` / `inf` / `-inf` 字面量：解析映射为对应 `Dec`，写出按 TOML 小写字面量输出。
6. TOML 日期/时间值没有独立值类型，解析为规范化文本 `Text`（保留原始 RFC 3339 词法形式）；反向写出时 `Text` 按普通 TOML 字符串输出，不自动恢复日期类型，文档需明确说明。
7. `Bin` 无 TOML 表示，写出返回 `UnsupportedValue`。
8. 对象键必须是合法 UTF-8；写出时按 TOML 规则选择裸键或引号键，必要时正确转义；非法 UTF-8 键返回 `InvalidUtf8`。
9. TOML 重复键返回 `DuplicateKey`，非法语法返回 `InvalidSyntax`（含位置信息）。

### 5.4 MessagePack API（`feature = "msgpack"`）

```rust
impl<'a> Doc<'a> {
    pub fn from_msgpack(buf: &'a [u8]) -> Result<Doc<'a>, Error>;
    pub fn from_msgpack_owned(buf: Vec<u8>) -> Result<Doc<'static>, Error>;
}

impl Doc<'_> {
    pub fn to_msgpack_vec(&self) -> Result<Vec<u8>, Error>;
    pub fn write_msgpack(&self, out: &mut impl std::io::Write) -> Result<(), Error>;
}
```

要求：

1. 支持标准 MessagePack 类型：nil、bool、int（i64 范围内）、float32/64、str、bin、array、map。
2. `str` 映射为 `Text`，`bin` 映射为 `Bin`；二者保持区分，不隐式互转。
3. `map` 映射为 `Object`；键仅接受 `str`（UTF-8 字符串）或 `bin`（字节串键），其他类型键返回 `InvalidKeyType`；同一 map 内重复键返回 `DuplicateKey`。
4. 无符号整数超过 `i64::MAX` 返回 `ValueOutOfRange`；`ext` 扩展类型首期返回 `UnsupportedType`（不静默丢弃类型信息）；截断输入返回 `Truncated` / `UnexpectedEof`。
5. 解码后可借用输入缓冲的字符串/键/字节串应零拷贝引用输入（阶段 2 实现并对齐 `Doc` 偏移模型）；自有输入接口不复制输入缓冲。
6. 编码输出保持 `Object` 成员顺序；`Dec` 默认按 f64 位型编码（有限值可保持最短宽度但需保证解码值等价，规范以确定性为准）；`Text` 非法 UTF-8 返回 `InvalidUtf8`。
7. 深度超限、长度越界、截断输入等畸形输入返回错误，不 panic、不越界。

### 5.5 格式值映射总表

| fh_data 值 | JSON | TOML | MessagePack |
|---|---|---|---|
| `Null` | `null` | 不支持（写出报 `UnsupportedValue`） | `nil` |
| `Bool` | `true` / `false` | `true` / `false` | `bool` |
| `Int` | JSON number（i64 范围） | 整数字面量（i64 范围） | 整数类型（i64 范围内） |
| `Dec` | 有限浮点数（非有限报错） | 浮点数（含 `nan` / `inf`） | float64（位型保留） |
| `Text` | 字符串 | 字符串 | `str` |
| `Bin` | 不支持（报错） | 不支持（报错） | `bin` |
| `Array` | 数组 | 数组 / 表数组 | `array` |
| `Object` | 对象（UTF-8 键） | 表（UTF-8 键） | `map`（`str`/`bin` 键） |

---

## 6. 错误模型扩展

在现有轻量 `Error` 上扩展错误类别（枚举保持可扩展），格式相关新增类别建议：

| 错误类别 | 使用场景 |
|---|---|
| `UnsupportedType` | 格式不支持该根类型（TOML 根非 Object）或值类型（MessagePack `ext`） |
| `UnsupportedValue` | 值在当前格式中无表示（JSON/TOML 的 `Bin`、TOML 的 `Null`、JSON 非有限浮点） |
| `InvalidKeyType` | 格式要求特定键类型（MessagePack map 非 str/bin 键） |
| `ValueOutOfRange` | 值超出值模型范围（MessagePack 无符号整数超 `i64::MAX`） |
| `InvalidSyntax` | 外部格式语法错误（JSON / TOML）；可复用位置的语义 |

既有错误类别复用：`DuplicateKey`（对象重复键）、`InvalidUtf8`（非法 UTF-8）、`ParseIntOverflow`（JSON 整数超 i64）、`NumberOutOfRange`（JSON 浮点越界/丢精度）、`Truncated` / `UnexpectedEof`（输入截断）、`DepthLimit`、`LimitExceeded`、`LengthOverflow`。上述新增类别在阶段 1 实现时同步补充到 `docs/ERROR_CODES.md`。

统一要求：

- 错误可 `Copy`/轻量、无堆分配；包含位置（偏移/行列按需计算）。
- 所有格式解析/生成失败返回 `Err`，不 panic、不返回部分文档、不泄漏资源。

---

## 7. 兼容性与版本影响

| 维度 | 影响 |
|---|---|
| FhBin 格式 | 不修改 |
| 现有公开 API | 不修改、不删除；新增格式 API 为增量 |
| 默认 feature | 由 `default = []` 变为 `default = ["formats"]`；0.4.0 起默认构建包含三类格式 API 但不包含 `serde`；核心 API/FhBin 行为不变 |
| `serde` feature | 保持现有行为；0.4.0 起格式 feature 不再依赖它，需显式启用 |
| 关闭默认 feature | `default-features = false` 时仅保留必需 `tracing`/`getrandom` 基线依赖，核心功能与测试不受影响 |
| 错误枚举 | 新增扩展变体；保持 `#[non_exhaustive]` 兼容 |
| 版本 | 已发布 0.2.0（默认 `formats`）；PRD v2.3、DESIGN v1.3、本升级方案 v1.0 |

---

## 8. 性能与资源要求

1. **核心零回归**：默认构建（包含格式依赖）与 `--no-default-features` 核心构建下，FhBin 编解码、访问、构造性能均不得因本次升级出现显著退化；通过既有基准门禁检查。
2. **格式功能独立基准**：
   - 为 JSON、TOML、MessagePack 各自建立固定语料基准（典型配置、数组密集、对象密集、字符串密集、小文档）；
   - 记录解析/生成吞吐、内存占用与分配次数；
   - JSON 与 MessagePack 的零拷贝路径需验证未转义字符串/键确实引用输入缓冲（指针归属测试）。
3. **阶段目标**：
   - 阶段 1（适配器基线）先保证正确性与可用的性能基线；
   - 阶段 2 针对 JSON 与 MessagePack 做零拷贝与热点优化，形成与主流同类实现的对照报告（MessagePack 对照满足 PRD 6.3 口径时同步记录）；
   - TOML 记录基线性能，不作为核心性能达标线强制项。
4. **特性组合开销**：未启用的格式代码不参与编译；启用多个格式 feature 时不得影响彼此语义与确定性。

---

## 9. 实施阶段与任务拆解

### 阶段 0：文档与规范基线（本次）

- [x] PRD 升级至 v2.3：新增格式支持需求与验收标准。
- [x] DESIGN 升级至 v1.3：新增格式适配 API 设计说明（规划章节）。
- [x] README 增加格式支持说明与示例。
- [x] 编写本升级方案 `docs/UPGRADE.md`。

### 阶段 1：Feature 脚手架与适配器基线

- [x] 在 `Cargo.toml` 增加 `json`、`toml`、`msgpack`、`formats` feature 与依赖声明，并将 `default` 设为 `["formats"]`。
- [x] 定义格式 API 签名、公开模块与重导出。
- [x] 扩展错误类别与映射/边界测试骨架。
- [x] 实现 JSON 适配：解析（严格规则、重复键、数值边界、UTF-8）与输出（确定性、`Bin`/非有限报错）。
- [x] 实现 TOML 适配：根表约束、`Null`/`Bin` 报错、日期文本映射、键处理。
- [x] 实现 MessagePack 适配：标准类型、键限制、整数范围、`ext` 报错。
- [x] 补齐单元测试与畸形输入测试；验证默认构建包含三类格式 API，`--no-default-features` 依赖树无第三方依赖。

**阶段完成标志**：默认构建包含并可用三种格式 API；格式映射与错误行为符合本方案；`--no-default-features` 可裁剪为纯核心零依赖；默认构建与现有测试全绿。

### 阶段 2：零拷贝与性能优化

- [x] JSON 解析实现借用输入的字符串/键零拷贝（无转义场景）；验证所有权与生命周期。
- [x] MessagePack 解码实现借用输入的零拷贝（`from_msgpack`）与自有缓冲解码（`from_msgpack_owned` 无复制）。
- [x] 输出路径优化：容量预估、流式写入、确定性编码；减少中间分配。
- [x] 建立格式基准脚本与固定语料；记录吞吐/内存/分配；与核心基准隔离，确保核心性能零回归。
- [x] 评估 TOML 性能是否满足目标场景，必要时优化。

**阶段完成标志**：JSON/MessagePack 零拷贝测试通过；格式基准报告产出；核心基准门禁通过。

### 阶段 3：加固与发布

- [x] 对三种格式解析器进行随机字节/位翻转/截断/超深嵌套畸形输入测试（不 panic、不越界）。
- [x] 完整 feature 矩阵测试：默认构建（`formats`）、`default-features = false`、单独开启 `json` / `toml` / `msgpack`、组合开启、`serde` 单独启用。
- [x] 更新 README、文档与变更记录；补充格式映射限制说明与示例。
- [x] 发布前检查：默认依赖、MSRV、clippy、fmt、文档构建、性能基准。
- [x] 版本发布与回退预案确认。

**阶段完成标志**：所有验收标准通过；文档与实现一致；可发布新版本。

---

## 10. 测试与验收计划

### 10.1 测试矩阵

| 测试类别 | 覆盖内容 |
|---|---|
| 往返测试 | 各格式可表示的值类型编解码等价；确定性输出（重复编码一致） |
| 映射边界 | JSON/TOML `Bin` 报错、TOML `Null` 报错、JSON 非有限浮点报错、MessagePack 无符号超 i64 报错、`ext` 报错、非法 map 键报错 |
| 语法与结构 | 严格 JSON 规则、重复键、TOML 语法与重复键、MessagePack 截断/越界/非法长度 |
| 深度与规模 | 深度 128 通过、129 报错；4 GiB 上限相关溢出检查 |
| 零拷贝 | JSON 无转义字符串/键、MessagePack 字符串/键/二进制引用输入缓冲（阶段 2） |
| 所有权 | `*_owned` 接口不泄漏、借用输入生命周期正确、`from_msgpack_owned` 无复制 |
| 错误 | 错误类别、位置、轻量无堆分配、失败不破坏状态、不 panic |
| Feature 矩阵 | 默认构建含三类格式 API；单独/组合启用；`default-features = false` 时无第三方依赖；`serde` 共存 |
| 性能 | 默认构建核心基准无回归；格式功能基准记录（JSON/MessagePack 对照报告） |

### 10.2 验收标准映射

- 对应 PRD AC-12：格式 API 功能、映射、错误与 feature 隔离验收。
- 对应 PRD AC-08：核心性能与 MessagePack 对照基准要求。
- 对应 PRD AC-10：`serde` feature 与格式 feature 的共存与关闭行为。

---

## 11. 风险与缓解

| 风险 | 影响 | 缓解措施 |
|---|---|---|
| 格式依赖进入默认构建 | 构建时间与依赖面扩大 | 格式模块隔离；提供 `default-features = false` 裁剪为核心零依赖；文档列明依赖与 MSRV |
| TOML 表达能力限制（无 Null、根必须表、日期类型无原生值） | 转换可能失败或有损 | 明确报错与文本映射规则；文档给出限制表；测试覆盖 |
| JSON/TOML 无二进制类型 | `Bin` 数据无法互通 | 返回 `UnsupportedValue`；引导使用 FhBin 或 MessagePack |
| MessagePack 键/扩展类型/整数范围差异 | 语义不一致或静默丢失 | 严格校验：仅 str/bin 键、超范围报错、ext 明确不支持 |
| 零拷贝解析与生命周期复杂 | 实现难度高、易出错 | 阶段 1 先所有权稳妥路径，阶段 2 引入零拷贝并用指针归属测试锁定 |
| format 依赖影响核心性能 | 违背核心性能目标 | 格式模块隔离 + 核心基准门禁（默认构建与 `--no-default-features` 双构建）；依赖树检查 |
| 多格式语义漂移 | 同一文档跨格式行为不一致 | 统一值映射总表与错误类别；共享映射测试集 |
| 测试组合膨胀 | CI 时间长 | 核心矩阵与格式矩阵分离；按 feature 组合并行运行 |

---

## 12. 发布与回滚检查单

发布前：

- [x] 默认构建（含三类格式 API）`cargo test`、`--no-default-features`、单独/组合 feature 矩阵测试全绿。
- [x] `cargo clippy --all-targets --all-features -- -D warnings` 通过。
- [x] `cargo fmt --all -- --check` 通过。
- [x] 默认构建确实包含 JSON / TOML / MessagePack 三类 API；`--no-default-features` 依赖树无第三方依赖。
- [x] 核心 FhBin/访问/构造基准无显著退化；格式基准报告归档。
- [x] README、PRD、DESIGN、UPGRADE 与变更记录同步。
- [x] API 文档示例可编译。

回滚：

- 格式能力虽默认启用，但均保留 feature 开关；可通过 `default-features = false` 或单独关闭对应 feature 回退，不影响核心 API 与 FhBin 数据格式。
- 若某格式实现出现严重问题，可在不修改核心代码的情况下将该格式从默认 `formats` 聚合中移除或改为显式 opt-in，并在变更说明中标注。
- 核心库版本向后兼容：已有 FhBin 文档与默认 API 行为不变。

---

## 13. 实施决策与已确认事项

1. **JSON 零拷贝**：已实现借用解析（`from_json` / `from_json_slice`）：无转义字符串与对象键直接引用输入缓冲；转义结果经可复用解析暂存写入文档 `aux` 缓冲，避免逐字符串临时分配；`from_json_owned` 将输入 `String` 缓冲直接移入文档（无复制）。
2. **JSON 输出**：仅提供紧凑、确定性的 `to_json_string` / `to_json_vec` 与流式 `write_json`；不提供美化缩进或选项接口。
3. **TOML 日期时间**：统一映射为规范化 RFC 3339 文本 `Text`（如 `1979-05-27 07:32:00Z` → `1979-05-27T07:32:00Z`、小数秒去除尾随零）；反向写出按普通 TOML 字符串输出，不可逆；不提供来源/类型辅助接口。
4. **TOML 解析实现**：0.2.0 使用 `toml` 0.8；0.4.0 迁移到 `toml_edit` 0.22（`default-features = false, features = ["parse", "unbounded"]`，无 `serde`），经 `ImDocument::parse` 读取 `Table`/`Item`/`Value` 并保留源 span；自有词法预扫描仍按 128 容器上限精确校验数组/内联表/点号键/表头深度（含字符串、字面量字符串、注释跳过），超限返回 `DepthLimit`；深度 >16 的文档在专用 16 MiB 栈线程中解析，避免解析器递归在调用方小栈（如 2 MiB 测试线程）上溢出。TOML 保持 owned 文档，作为基线性能记录（不作为零拷贝或核心性能达标线）。
5. **MessagePack 实现**：自有严格解码/确定性编码实现（不依赖 serde 中间表示），`from_msgpack` 对 `str`/`bin`/map 键零拷贝引用输入；`from_msgpack_owned` 直接移动输入 `Vec<u8>` 为主缓冲不复制；编码整数按最短 tag、`Dec` 固定 `float64`（`0xcb`，位型保留），对象顺序保持；对象键合法 UTF-8 编码为 `str`、非法 UTF-8 编码为 `bin` 保持字节语义；`ext` 保持 `UnsupportedType`，不静默丢弃类型信息；时间戳等扩展后续按需求扩展。
6. **依赖选型与 MSRV**：0.4.0 起库可选依赖为 `serde`（仅 `serde` feature）与 `toml_edit`（仅 `toml` feature，`default-features = false, features = ["parse", "unbounded"]`）；`serde_json`/`rmp-serde`/`toml` 仅保留为 dev-dependencies 供基准/对照与测试使用，不进入库依赖树。JSON/MessagePack/TOML 的解析与写出均由本库适配层提供，TOML 通过 `toml_edit::ImDocument` 读取语法树/span、由自有确定性写出器生成。`rust-version = "1.85"`（受核心 `const` 数值转位 API 1.83 与可选依赖/测试工具链约束；MSRV 适用于库及正常依赖，dev-dependencies 如 `zerompk` 需更新工具链）。`default-features = false` 时依赖树仅含 `fh_data` 与必需 `tracing`/`getrandom` 基线闭包。
7. **错误与 I/O**：新增 `UnsupportedType`、`UnsupportedValue`、`InvalidKeyType`、`ValueOutOfRange`、`InvalidSyntax` 已记录于 `docs/ERROR_CODES.md`；`write_json` / `write_msgpack` 的底层 `io::Write` 失败映射为 `InvalidOperation`，写出前先完成文档校验避免部分输出。

8. **外部格式资源限制（后置完善）**：复用现有 `DecodeLimits`，新增 `from_json_with_limits`、`from_json_slice_with_limits`、`from_json_owned_with_limits`、`from_msgpack_with_limits`、`from_msgpack_owned_with_limits`、`from_toml_with_limits`；按节点数/键数/逻辑分配字节（节点 16B、KeyRef 8B + aux/转义暂存）约束不可信输入，超限返回 `LimitExceeded`；默认入口保持不受限且不改变正常路径行为。限制说明见 README/DESIGN，测试见 `tests/format_limits.rs`。
10. **0.3.0 tracing 基线（后置依赖调整）**：按 FastHIL ARCHITECTURE §8.11 / ADR 0003，`tracing = "0.1"` 与 `getrandom = "0.4"` 成为必需默认依赖（不通过 feature 关闭），新增 trace 级 Span/错误事件与 `TraceContext`/`with_trace_context`；上文的“核心零第三方依赖”表述由“关闭格式/serde 依赖后仅保留 tracing 基础依赖”取代。
11. **0.4.0 重构实现**：SourceMap/Diagnostic（`source.rs`/`diagnostic.rs`）、共享 TraceContext helper（`trace.rs`）、merge/diff/patch（`merge.rs`/`diff.rs`）、canonical v1 流式摘要（`canonical.rs`，规范 `docs/CANONICAL.md`）、可选 schema（`schema.rs`，feature `schema`）、流式游标/内存核算（`stream.rs`）、格式/serde 解耦（§4）与基准/验收见 `docs/REFACTOR_REPORT.md`、`docs/adr/0004-refactor-0.4.md`。
9. **测试与基准工程完善（后置加固）**：新增 JSON/TOML/MessagePack curated conformance 用例与参考实现差分（`tests/conformance_*.rs`）；确定性属性往返/编辑模型测试（`tests/property_roundtrip.rs`）；格式分配、零拷贝、短写/失败 writer 测试（`tests/format_alloc.rs`）；TOML 词法深度扫描测试（`tests/toml_scanner.rs`）；错误元数据测试（`tests/error_metadata.rs`）；API 契约、并发读与 doctests/compile-fail 示例（`tests/contract.rs`、`crate/format` 文档）；FhBin 整数边界 golden 与嵌套数组索引测试（`tests/encoder_boundaries.rs`）。Fuzz 目标新增 `fhbin_encode`、`docmut_edit` 并扩展格式 writer 覆盖；CI 增加跨平台（Linux/macOS/Windows）、覆盖率上传、fuzz 构建检查、doc tests 与 1.85 库目标 MSRV 检查；格式基准新增 `formats_baseline.json` 固定语料校验和/吞吐/分配数门禁。

*升级方案结束。实施过程中若发现与 PRD/DESIGN 不一致，以 PRD 需求为准并同步修订本文档与 DESIGN。*
