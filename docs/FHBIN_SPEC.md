# FhBin 格式规范

| 项 | 内容 |
|---|---|
| 格式名称 | FhBin |
| 格式版本 | 1 |
| 状态 | 生效（实现 `fh_data` 0.1.0 的规范来源） |
| 关联文档 | `docs/PRD.md`、`docs/DESIGN.md` |

FhBin 是 `fh_data` 的单一、确定性、紧凑二进制文档格式。本规范定义 version 1 的字节布局、编码规则、解码校验规则与版本演进策略。

## 1. 约定

1. 所有多字节整数采用**小端字节序**。
2. `u8`、`u16`、`u32`、`u64` 为无符号整数；`i64` 为二进制补码有符号整数；`f64` 为 IEEE-754 双精度位型。
3. **VarInt**：无符号 LEB128，每字节低 7 位为数据、最高位为续位，编码值范围为 `u64`。
   - 必须使用**最短形式**：最后一个字节的数据位不得为 0（即不允许补零扩展）。
   - 最多 10 字节；第 10 字节只能为 `0x01`（第 63 位），其余值或续位均非法。
   - 解码器遇到超长、溢出或非最短 VarInt 必须返回错误。
4. 线格式中所有长度、计数均不得超过 `u32::MAX`；超过返回长度/规模错误。
5. 单文档字节数不超过 `u32::MAX`（头部 `total_len` 为 `u32`）。

## 2. 总体布局

文件由 24 字节头部与三个连续区段构成：

```text
+--------------------+ 偏移 0
| Header (24 bytes)  |
+--------------------+ 偏移 24
| Node stream        | node_len 字节
+--------------------+ 偏移 24 + node_len
| Key dictionary     | dict_len 字节（仅当 flags.KEY_DICT = 1）
+--------------------+ 偏移 24 + node_len + dict_len
| Extra segment      | extra_len 字节（仅当 flags.EXTRA = 1）
+--------------------+
```

头部字段：

| 偏移 | 大小 | 字段 | 说明 |
|---:|---:|---|---|
| 0 | 4 | `magic` | ASCII `"FHB1"` |
| 4 | 1 | `version` | 必须为 `1`；其它值返回 `UnsupportedVersion` |
| 5 | 1 | `flags` | bit0 `KEY_DICT`；bit1 `EXTRA`；bit2..7 必须为 0 |
| 6 | 2 | `reserved` | 必须为 0 |
| 8 | 4 | `total_len` | 文档总字节数（含头部），`u32` LE |
| 12 | 4 | `node_len` | 节点流字节数 |
| 16 | 4 | `dict_len` | 键字典字节数 |
| 20 | 4 | `extra_len` | 附加段字节数 |

头部不变量（解码必须全部校验）：

1. 输入至少 24 字节；`magic == "FHB1"`；`version == 1`；未知 `flags` 位为 0；`reserved == 0`。
2. `24 + node_len + dict_len + extra_len == total_len`，且该和不超出 `u32::MAX`。
3. `total_len == input.len()`：输入切片必须恰好是一个完整文档；声明之外的尾随字节、以及不足声明的截断输入均返回错误。流式/拼接场景由调用方按 `total_len` 切分后传入。
4. `KEY_DICT` 置位当且仅当 `dict_len > 0`；`EXTRA` 置位当且仅当 `extra_len > 0`。

## 3. 节点流

节点流是从根节点开始、按**前序（DFS 先序）**展开的单一节点序列，必须以一个根节点覆盖整个节点流，不允许孤儿节点、多根或多余字节。

```text
node      := tag payload
tag 0x00  := Null
tag 0x01  := Bool(false)
tag 0x02  := Bool(true)
tag 0x03  := Int    payload = zigzag_varint(i64)
tag 0x04  := Dec    payload = u64 LE（IEEE-754 位型原样）
tag 0x05  := Text   payload = varint(len) suffix(len)
tag 0x06  := Bin    payload = varint(len) suffix(len)
tag 0x07  := Array  payload = varint(child_count) node*
tag 0x08  := Object payload = varint(child_count) member*
member    := keyref node
keyref    := inline_key | dict_index
inline_key:= varint(len) suffix(len)            (flags.KEY_DICT = 0)
dict_index:= varint(dict_index)                 (flags.KEY_DICT = 1)
```

规则：

1. `tag` 仅取 `0x00..=0x08`，其余为非法标签错误。
2. **Bool** 无负载，线格式区分为 `0x01`（false）与 `0x02`（true）。
3. **Int**：`zigzag(i64) = ((v << 1) ^ (v >> 63)) as u64`，按 VarInt 编码。解码为 `((u >> 1) as i64) ^ -((u & 1) as i64)`。覆盖 `i64` 全范围。
4. **Dec**：8 字节 `f64::to_bits()` 小端原样编码，不做规范化：`-0.0` 的符号位、任意 `NaN` 位型、`±Inf` 均逐位往返。解码器必须按位型还原，不得改写 NaN 的负载。
5. **Text / Bin**：`len` 为 VarInt 且不得超过当前区段剩余字节数；随后是恰好 `len` 个原始字节。`Text` 字节逻辑上应表示 UTF-8，但解码**不校验** UTF-8（惰性校验）：原始字节可通过原始字节访问接口读取，只有 `&str` 访问、严格校验与编码时才会校验并可能返回 `InvalidUtf8`。`Bin` 为任意字节。
6. **Array / Object**：`child_count` 为直接子节点数；随后按前序紧跟其子节点（Object 的每个成员前有一个 `keyref`）。空容器 `child_count = 0`。
7. **对象键**：键为任意字节序列（不要求 UTF-8）。同一对象内所有成员键必须按**字节精确比较唯一**，重复键必须返回 `DuplicateKey`；不同对象之间可重复。空键合法。
8. **深度上限**：最多 128 层同时打开的非空/空容器嵌套（即根容器为第 1 层，最多 128 个嵌套容器；第 129 个容器无论是否为空均返回 `DepthLimit`）。最内层容器内允许标量叶子。解码器必须使用定长栈校验，避免恶意输入导致栈溢出。
9. 节点流解析结束后，读取位置必须恰好等于 `24 + node_len`，栈必须清空且根节点子树覆盖全部节点。

字典模式下的 `dict_index` 必须小于字典条目数；否则返回结构错误。

## 4. 键字典

仅当 `flags.KEY_DICT = 1` 时存在，位于节点流之后，布局为：

```text
dict := varint(entry_count) (varint(len) suffix(len))*
```

1. 每个条目是 `len` 字节的原始键（可为空）。条目数、条目长度均不得越出字典区段；解析完 `entry_count` 个条目后必须恰好耗尽 `dict_len` 字节（区段内尾随数据非法）。
2. 成员 `keyref` 使用 `varint(dict_index)` 引用条目。
3. 解码器必须按解码后的键字节校验同一对象内唯一性（包括字典中存在字节相同但下标不同的条目的畸形输入）。
4. **规范编码器的字典决策**（确定性、按需启用）：
   - 待编码节点数 `node_count`（子树节点数，含容器自身）`< 128` 时，直接使用内联键，不产生字典。
   - `node_count >= 128` 时，按前序遍历顺序采样**前 48 个成员键**，对其字节计算 FNV-1a 64 位哈希；若采样中出现哈希重复则启用 `KEY_DICT`，否则退回内联。
   - 启用字典时，键按**首次出现顺序**分配 `dict_index`（按字节比较，首次出现即登记）；字典段位于节点流之后，头部 `dict_len` 回填其字节数。编码器应使用哈希查找避免宽对象上的 O(m²) 去重。
   - 采样仅比较哈希，允许假阳性（多余启用字典），不影响正确性；解码器必须同时支持内联与字典两种形态，字典的启用阈值与采样长度可在保持格式版本的前提下优化演进。

## 5. 附加段

`flags.EXTRA` 置位时存在，长度为 `extra_len`，内容不透明。

1. 解码器按 `extra_len` 校验边界后整段跳过，不解释内容、不参与节点寻址。
2. 规范编码器当前版本**永不产生非空附加段**（`EXTRA = 0`、`extra_len = 0`），因此规范编码结果唯一。
3. 未知 `flags` 位必须为 0 并被拒绝。

## 6. 确定性与规范化编码

同一逻辑文档的规范编码结果唯一且确定：

1. 节点顺序为前序；对象成员保持输入顺序；键字典顺序为首次出现顺序（不依赖哈希顺序）。
2. VarInt 只用最短形式；Bool 线格式按值确定；Int 使用 zigzag VarInt；Dec 按位型原样写入。
3. 字典启用决策由确定性采样规则决定（不使用随机种子）。
4. 不输出附加段。
5. 编码器遇到非法 UTF-8 的 `Text` 必须返回 `InvalidUtf8`（`TEXT_VALIDATED` 可用时跳过重复校验），不产生部分成功结果。
6. 编码器输出不得超出 `u32::MAX` 字节；超出返回长度错误。

解码器必须接受所有符合本规范的文档（包括合法的附加段以及非规范但结构合法的字典条目安排）；畸形输入下列任一情况必须返回错误且不得 panic、越界或返回部分文档：

- 头部非法（长度不足、magic、version、flags、reserved、长度和不一致、长度与输入不符、尾随数据）；
- VarInt 非最短/溢出/截断；
- 非法 tag、截断负载、长度越界、子节点数与流长度不符；
- 多根、孤儿节点、节点流未恰好耗尽、字典段未恰好耗尽；
- 对象重复键；
- 深度超过 128；
- 字典下标越界。

## 7. 版本演进

1. 当前只接受 `version = 1`；其它版本返回 `UnsupportedVersion`，不做跨版本兼容解析。
2. 同版本内 `tag` 取值 `0x00..=0x08` 固定，不扩展新 tag；任何语义变更须递增 `version`。
3. 新增可选区段应使用新 flag 位 + 头部长度字段；旧实现遇到未知 flag 位必须拒绝。现有可选区段（键字典、附加段）可继续按长度跳过。
4. 头部 `reserved` 字段保留为 0，未来使用须同步递增版本。

## 8. 错误类别映射（建议）

| 情形 | 错误类别 |
|---|---|
| 头部不足/截断输入 | `Truncated` |
| magic/version 之外头部字段非法、长度和不一致 | `InvalidHeader` |
| version ≠ 1 | `UnsupportedVersion` |
| 节点流提前结束/缺少字节 | `UnexpectedEof` 或 `Truncated` |
| 非法 tag | `InvalidTag` |
| VarInt 非最短/溢出/超过 10 字节 | `InvalidVarint` |
| 长度溢出 | `LengthOverflow` |
| 越界下标/过大条目数 | `LimitExceeded` / `InvalidStructure` |
| 嵌套超过 128 | `DepthLimit` |
| 对象重复键 | `DuplicateKey` |
| 结构不完整/尾随/孤儿 | `InvalidStructure` |
| Text 非法 UTF-8（访问/严格校验/编码） | `InvalidUtf8` |

具体错误类别可能随实现扩展（`ErrorCode` 为 `#[non_exhaustive]`），但失败必须返回 `Err`。
