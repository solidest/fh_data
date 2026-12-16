# FhBin 格式规范

| 项 | 内容 |
|---|---|
| 格式名称 | FhBin |
| 格式版本 | 2 |
| 状态 | 生效（当前唯一格式；v1 已移除，不做 v1 兼容解析） |
| 关联文档 | `docs/PRD.md`、`docs/DESIGN.md`、`docs/adr/0001-fhbin-v2-format.md` |

FhBin 是 `fh_data` 的单一、确定性、紧凑二进制文档格式。本规范定义 version 2 的字节布局、编码规则、解码校验规则与版本演进策略。自 2026-12-16 升级起，`fh_data` 仅接受和产生 version 2；旧 version 1 不再支持。

## 1. 约定

1. 所有多字节整数采用**小端字节序**。
2. `u8`、`u16`、`u32`、`u64` 为无符号整数；`i64` 为二进制补码有符号整数；`f64` 为 IEEE-754 双精度位型。
3. **VarInt**：无符号 LEB128，每字节低 7 位为数据、最高位为续位，编码值范围为 `u64`。
   - 必须使用**最短形式**：最后一个字节的数据位不得为 0（即不允许补零扩展）。
   - 最多 10 字节；第 10 字节只能为 `0x01`（第 63 位），其余值或续位均非法。
   - 解码器遇到超长、溢出或非最短 VarInt 必须返回错误。
4. 长度与计数在编码时不得超过 `u32::MAX`；解码时头部与各段之和不得超过 `u32::MAX`。
5. 单文档字节数不超过 `u32::MAX`。
6. **规范编码唯一**：任何逻辑文档在当前版本下只有一种合法编码表示；解码器必须拒绝同一值/结构的非规范 tag 形式（见第 3 节）。

## 2. 总体布局

文件由紧凑头部与最多三个连续区段构成。头部长度取决于 `flags`：

```text
+---------------------------+
| Header (10 / 14 / 18 B)   |
+---------------------------+  offset = header_len
| Node stream               | node_len 字节
+---------------------------+  offset = header_len + node_len
| Key dictionary            | dict_len 字节（仅当 flags.KEY_DICT = 1）
+---------------------------+
| Extra segment             | extra_len 字节（仅当 flags.EXTRA = 1）
+---------------------------+
```

头部字段：

| 偏移 | 大小 | 字段 | 说明 |
|---:|---:|---|---|
| 0 | 4 | `magic` | ASCII `"FHB2"` |
| 4 | 1 | `version` | 必须为 `2`；其它值返回 `UnsupportedVersion` |
| 5 | 1 | `flags` | bit0 `KEY_DICT`；bit1 `EXTRA`；bit2..7 必须为 0 |
| 6 | 4 | `node_len` | 节点流字节数，`u32` LE |
| 10 | 4 | `dict_len` | 仅当 `flags.KEY_DICT = 1` 时存在，`u32` LE；必须 > 0 |
| 10 或 14 | 4 | `extra_len` | 仅当 `flags.EXTRA = 1` 时存在，`u32` LE；必须 > 0 |

头部长度：`flags` 无 dict/extra 时为 **10** 字节；仅 dict 或仅 extra 为 **14** 字节；两者均置位为 **18** 字节。规范编码器永不产生 extra 段，因此规范输出头部为 10 或 14 字节。

头部不变量（解码必须全部校验）：

1. 输入至少 10 字节；`magic == "FHB2"`；`version == 2`；未知 `flags` 位为 0。
2. 按 flags 读取可选长度字段；对应 flag 置位时该长度字段必须存在且 > 0；flag 未置位时该区段长度为 0。
3. `header_len + node_len + dict_len + extra_len` 不得超过 `u32::MAX`（溢出返回 `InvalidHeader`），且必须等于 `input.len()`：大于输入长度返回 `Truncated`，小于输入长度（尾随字节）返回 `InvalidStructure`。流式/拼接场景由调用方按完整文档边界切分后传入。

## 3. 节点流

节点流从根节点开始、按**前序（DFS 先序）**展开，必须以一个根节点覆盖整个节点流，不允许孤儿节点、多根或多余字节。

### 3.1 Tag 表

| Tag 范围 | 含义 | 负载 |
|---|---|---|
| `0x00` | Null | 无 |
| `0x01` | Bool(false) | 无 |
| `0x02` | Bool(true) | 无 |
| `0x03` | Int（非 fixint 范围） | `zigzag_varint(i64)` |
| `0x04` | Dec | 8 字节 `f64` 位型 |
| `0x05` | Text（长形式，`len > 15`） | `varint(len)` + `suffix(len)` |
| `0x06` | Bin（长形式，`len > 15`） | `varint(len)` + `suffix(len)` |
| `0x07` | Array（长形式，`child_count > 15`） | `varint(child_count)` + `node*` |
| `0x08` | Object（长形式，`child_count > 15`） | `varint(child_count)` + `member*` |
| `0x09..=0x18` | 短 Text，`len = tag - 0x09`（0..15） | `suffix(len)` |
| `0x19..=0x28` | 短 Bin，`len = tag - 0x19`（0..15） | `suffix(len)` |
| `0x29..=0x38` | 短 Array，`child_count = tag - 0x29`（0..15） | `node*` |
| `0x39..=0x48` | 短 Object，`child_count = tag - 0x39`（0..15） | `member*` |
| `0x49..=0xE8` | FixInt，`value = tag - 0x49 - 32`（-32..=127） | 无 |
| `0xE9..=0xFF` | 保留非法标签 | — |

```text
member    := keyref node
keyref    := inline_key | dict_index
inline_key:= varint(len) suffix(len)            (flags.KEY_DICT = 0)
dict_index:= varint(dict_index)                 (flags.KEY_DICT = 1)
```

### 3.2 规则与规范化

1. **Bool**：分别使用 `0x01`（false）与 `0x02`（true）。
2. **Int**：`-32..=127` 必须使用单字节 FixInt tag；范围外必须使用 `0x03 + zigzag_varint`。`zigzag(i64) = ((v << 1) ^ (v >> 63)) as u64`，还原 `((u >> 1) as i64) ^ -((u & 1) as i64)`，覆盖 `i64` 全范围。`0x03` 编码的值若落在 `-32..=127` 内属于非规范形式，返回 `InvalidStructure`。
3. **Dec**：8 字节 `f64::to_bits()` 小端原样编码，不规范化：`-0.0` 符号位、任意 `NaN` 位型、`±Inf` 均逐位往返。解码器必须按位型还原。
4. **Text / Bin**：`len <= 15` 必须使用短 tag（短形式无独立长度字节）；`len > 15` 必须使用 `0x05`/`0x06` 加最短 VarInt 长度。长形式长度 `<= 15` 属于非规范形式，返回 `InvalidStructure`。负载必须完整落在节点流内。`Text` 逻辑上表示 UTF-8，但解码**不校验** UTF-8（惰性校验）：原始字节可通过原始字节接口访问，`&str` 访问、严格校验与编码时才校验并可能返回 `InvalidUtf8`。`Bin` 为任意字节。
5. **Array / Object**：`child_count <= 15` 必须使用短容器 tag；`child_count > 15` 必须使用 `0x07`/`0x08` 加最短 VarInt 计数（且计数不得超过剩余节点流字节数）。长形式计数 `<= 15` 属于非规范形式，返回 `InvalidStructure`。空容器使用短 tag `0x29`/`0x39`。子节点按前序紧跟容器。
6. **对象键**：键为任意字节序列（不要求 UTF-8）。同一对象内所有成员键必须按字节精确比较唯一，重复键返回 `DuplicateKey`；不同对象间可重复。空键合法。
7. **深度上限**：最多 128 层同时打开的容器嵌套（根容器为第 1 层；第 129 个容器无论是否为空均返回 `DepthLimit`）。解码器必须使用定长栈校验，避免恶意输入栈溢出。
8. 节点流解析结束后读取位置必须恰好为 `header_len + node_len`，栈必须清空且根节点子树覆盖全部节点。

字典模式下 `dict_index` 必须小于字典条目数；否则返回 `InvalidStructure`。

## 4. 键字典

仅当 `flags.KEY_DICT = 1` 时存在，位于节点流之后，布局为：

```text
dict := varint(entry_count) (varint(len) suffix(len))*
```

1. 每个条目是 `len` 字节的原始键（可为空）。条目数、条目长度不得越出字典区段；解析完 `entry_count` 个条目后必须恰好耗尽 `dict_len` 字节（区段内尾随数据非法）。
2. 成员 `keyref` 使用 `varint(dict_index)` 引用条目。
3. 解码器必须按解码后的键字节校验同一对象内唯一性（包括字典中字节相同但下标不同的畸形输入）。
4. **规范编码器的字典决策**（确定性、按需启用）：
   - 待编码节点数 `node_count`（子树节点数，含容器自身）`< 128` 时直接使用内联键，不产生字典。
   - `node_count >= 128` 时，按前序顺序采样前 48 个成员键，计算 FNV-1a 64 位哈希；若采样中出现哈希重复则启用 `KEY_DICT`，否则退回内联。
   - 启用字典时键按首次出现顺序分配 `dict_index`（按字节比较，首次出现即登记）；字典段位于节点流之后，头部 `dict_len` 回填其字节数；编码器使用哈希查找避免宽对象 O(m²) 去重。
   - 采样仅比较哈希，允许假阳性（多余启用字典），不影响正确性；解码器必须同时支持内联与字典两种形态。

## 5. 附加段

`flags.EXTRA` 置位时存在，长度为 `extra_len`（>0），内容不透明。

1. 解码器按 `extra_len` 校验边界后整段跳过，不解释内容、不参与节点寻址。
2. 规范编码器当前版本**永不产生附加段**（`EXTRA = 0`，头部无 `extra_len` 字段）。
3. 未知 `flags` 位必须为 0 并被拒绝。

## 6. 确定性与规范化编码

同一逻辑文档的规范编码结果唯一且确定：

1. 节点顺序为前序；对象成员保持输入顺序；键字典顺序为首次出现顺序（不依赖哈希顺序）。
2. VarInt 只用最短形式；Bool/Int/FixInt/短容器/短字符串 tag 按上述规范选择；Dec 按位型原样写入。
3. 字典启用决策由确定性采样规则决定（不使用随机种子）。
4. 不输出附加段；头部长度按 flags 固定为 10/14 字节。
5. 编码器遇到非法 UTF-8 的 `Text` 返回 `InvalidUtf8`（`TEXT_VALIDATED` 可用时跳过重复校验），不产生部分成功结果。
6. 编码器输出不得超出 `u32::MAX` 字节；超出返回长度错误。

解码器必须接受所有符合本规范的文档，且对下列畸形输入返回错误、不 panic、不越界、不返回部分文档：

- 头部非法（长度不足、magic、version、flags、长度字段与 flags 不一致、长度和溢出、截断输入、尾随数据）；
- VarInt 非最短/溢出/截断；
- 非法 tag（`0xE9..=0xFF`）、非规范长形式（`0x03` 的 fixint 值、长 Text/Bin len≤15、长容器 count≤15）；
- 截断负载、长度/计数越界、子节点数与流长度不符；
- 多根、孤儿节点、节点流未恰好耗尽、字典段未恰好耗尽；
- 对象重复键；
- 深度超过 128；
- 字典下标越界。

## 7. 版本演进

1. 当前只接受 `version = 2`；其它版本（包括已移除的 version 1）返回 `UnsupportedVersion`，不做跨版本兼容解析。
2. 同版本内 tag 表（`0x00..=0xE8` 及保留区 `0xE9..=0xFF`）固定；任何语义变更须递增 `version`。
3. 新增可选区段应使用新 flag 位 + 头部长度字段；旧实现遇到未知 flag 位必须拒绝。现有可选区段（键字典、附加段）可继续按长度跳过。
4. 规范编码器输出字节在版本内稳定；`tests/golden.rs` 锁定内联与字典两种 golden 向量；`tests/fhbin.rs` 覆盖非规范 tag 拒绝对抗。

## 8. 错误类别映射（建议）

| 情形 | 错误类别 |
|---|---|
| 输入不足 / 声明长度超出输入 | `Truncated` |
| magic/节点长度非法、flags/长度字段不一致、长度和溢出 | `InvalidHeader` |
| version ≠ 2（含 v1） | `UnsupportedVersion` |
| 节点流提前结束/缺少字节 | `UnexpectedEof` 或 `Truncated` |
| 保留 tag / 未知 tag | `InvalidTag` |
| 非规范 tag（长形式用于小值、`0x03` 编码 fixint 值） | `InvalidStructure` |
| VarInt 非最短/溢出/超过 10 字节 | `InvalidVarint` |
| 长度溢出 | `LengthOverflow` |
| 越界下标/过大条目数 | `LimitExceeded` / `InvalidStructure` |
| 嵌套超过 128 | `DepthLimit` |
| 对象重复键 | `DuplicateKey` |
| 结构不完整/尾随/孤儿 | `InvalidStructure` |
| Text 非法 UTF-8（访问/严格校验/编码） | `InvalidUtf8` |
| 解码资源限制超限 | `LimitExceeded` |

具体错误类别可能随实现扩展（`ErrorCode` 为 `#[non_exhaustive]`），但失败必须返回 `Err`。
