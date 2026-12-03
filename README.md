# wpsio

[![Crates.io](https://img.shields.io/crates/v/wpsio.svg)](https://crates.io/crates/wpsio)
[![Documentation](https://docs.rs/wpsio/badge.svg)](https://docs.rs/wpsio)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

金山 WPS Writer（`.wps`）保真读写器，Rust 实现。原生二进制样本和复现命令见[接入说明](INTEGRATION.md#原生二进制-wps-表格和验证)。

## 快速开始

```rust
use wpsio::WriterSource;

let input = std::fs::read("input.wps")?;
match WriterSource::from_bytes(&input)? {
    WriterSource::Binary(mut doc) => {
        println!("{}", doc.document().text);
        let formatting = doc.document().formatting()?;
        println!("{} character runs", formatting.characters.len());
        doc.replace_text_range(0..5, "Hello")?;
        std::fs::write("output.wps", doc.to_bytes()?.as_ref())?;
    }
    WriterSource::Ooxml { package, .. } => {
        // 保留完整输入，交给已有的 OOXML 引擎。
        std::fs::write("output.wps", package)?;
    }
}
# Ok::<(), wpsio::WpsError>(())
```

## API 概览

| 类型 | 用途 |
|---|---|
| `WriterSource` / `BinaryWriter` | 根据内容分流，提供 OOXML 原包与二进制保真编辑 |
| `Formatting` | 二进制样式、字体、字符与段落的 UTF-16 区间 |
| `OoxmlWriter` | OOXML 部件的保真读写、局部 XML 编辑和关联部件增删 |
| `OoxmlTable` / `BinaryTable` | 逻辑网格、行、单元格、合并和嵌套关系 |
| `ThemeFonts` | 从 OOXML 主题和语言设置解析文字字体槽 |
| `ThemeColors` | 解析 OOXML 主题映射及文字、边框和底纹颜色 |
| `SectionHeaders` | 获取各节首页、奇偶页的页眉页脚及继承关系 |
| `BinaryNumbering` | 读取二进制文档的列表级别和实例覆盖 |
| `EffectiveParagraph` / `BinaryFormatting` | OOXML 有效格式和二进制命名样式／直接格式 |
| `SectionLayout` / `TableRowProperties` | 二进制分节和表行的直接属性 |
| `WpsDocument` | 低层二进制接口 |
| `WpsDocument::set_text_in_place` | **L3 等长替换**，只改文本字节，结构全保留 |
| `WpsDocument::set_text` | L2 变长替换，重建 CLX 与 FKP 页 |
| `Container` | OLE2 容器层，`locate_stream` / `write_in_place` |
| `Fib` | MS-DOC 文件信息块解析 |
| `Clx` / `Piece` | 片段表读写 |
| `Table` / `Block` | 表区域块寻址 |
| `fkp` | FKP 页与 `PlcfBteChpx` / `PlcfBtePapx` |
| `WpsError` / `WpsFormatError` | 错误类型 |

## 集成

Wordcraft 可以将 WPSIO 作为独立 Cargo 依赖。对接接口、WPS Writer 功能清单和保真验收范围见
[集成指南](INTEGRATION.md)。

## 许可证

MIT OR Apache-2.0 双许可。

## 目标

| 级别 | 定义 | 状态 |
|---|---|---|
| L1 | 文本可读，WPS 能打开 | ✅ |
| L2 | 变长全文重建 | 可能丢失结构和格式 |
| **L3** | **除目标改动外逐字节相同** | 等长文字编辑 |

## 既有 WPS 12.0 样本记录

```
L3: IDENTICAL (9728 -> 9728 bytes)
WPS 打开: text=Hello WPS len=10, paras=1
```

WPS 12.0 打开原地改写后的文件，无修复提示，内容完整。

### 复杂 / 长文档验证

三个样本由 WPS 12.0 通过 COM 接口生成（`G:\ai\wps-samples\gen.ps1`），
覆盖表格、字段、多段落与超长文本：

| 样本 | 大小 | 段落 | 表格 | 原文 UTF-16 单元 |
|---|---|---|---|---|
| `complex.wps` | 12,288 B | 19 | 1 | 239 |
| `long.wps` | 61,952 B | 201 | 0 | 20,293 |
| `vlong.wps` | 413,226 B | 2,001 | 0 | 142,894 |

原地改写后 WPS 打开实测：

| 样本 | 字节数 | 差异字节 | 大小 | WPS 打开结果 |
|---|---|---|---|---|
| `complex.wps` | 12,288 → 12,288 | 5 | 不变 | 226 字符 / 19 段 / 1 表 |
| `long.wps` | 61,952 → 61,952 | 5 | 不变 | 20,293 字符 / 201 段 |
| `vlong.wps` | 413,226 → 413,226 | 5 | 不变 | 142,894 字符 / 2,001 段 |

三者均无修复提示，差异只落在 `0x1600..0x1608` 的文本区。

### 图文混排文档验证

`rich.wps` 由 WPS 12.0 COM 生成（`G:\ai\wps-samples\gen2.ps1`），
17,920 字节，覆盖标题样式、粗体、斜体、下划线、彩色文字、字号变化、
项目符号、4×4 表格、内嵌图片、超链接与页码字段。

| 项目 | 原文件 | L3 原地改写后 |
|---|---|---|
| 字节数 | 17,920 | 17,920（不变） |
| 差异字节 | — | 5（`0x1600..0x1608`） |
| 字符数 | 306 | 306 |
| 段落数 | 32 | 32 |
| 表格 | 1 个，4×4，单元格 `R1 C1` | 同左 |
| 内嵌图片 | 1 | 1 |
| 超链接 | 1 | 1 |
| 字段 | 2 | 2 |
| 首段样式 | `Heading 1` | `Heading 1` |

WPS 12.0 打开无修复提示，首字符已变为写入的 `WPSIO` 标记。

该文件比纯文本文档多出 `Data` 流，用于存放图片：

| 流 | 字节数 | 扇区 |
|---|---|---|
| `WordDocument` | 9,216 | 18 |
| `0Table` | 23,168 | 46 |
| `Data` | 17,408 | 34 |
| `WpsCustomData` | 512 | 1 |

`Data` 的 34 个扇区横跨 `0xBC0`–`0x3A00`，被正确避让——只改文本区
5 个字节，图片、表格、格式、超链接、字段全部原样保留。

### `.et` / `.dps` 的容器结构

`rich.et`（20,992 字节，由 `KET.Application` 生成，含合并单元格、公式、
边框）与 `rich.dps`（`KWPP.Application` 生成，两页）用于验证另外两种格式。

**`.et` 的流布局**（`rich.et`，`dirStart=1`，`miniFatStart=35`）：

| 流 | 大小 | 存储方式 | 位置 |
|---|---|---|---|
| `Workbook` | 16,429 | 常规扇区 ×33 | 扇区 2，`0x600` |
| `ETExtData` | 578 | 迷你槽 ×10 | 槽 0，`0x4A00` |
| `SummaryInformation` | 224 | 迷你槽 ×4 | 槽 10，`0x4C80` |
| `DocumentSummaryInformation` | 424 | 迷你槽 ×7 | 槽 14，`0x4D80` |

`root` 链 3 个扇区（`0x24` 起），承载 1,344 字节迷你流。
`Workbook` 超过 4096 字节走常规扇区，`ETExtData` 等小流走迷你流——
与 `.wps` 的判定规则完全一致。

**`.dps` 双格式（重要）**：WPS 保存 `.dps` 时可能是 OLE2，也可能是
ZIP/OOXML，取决于保存方式：

| 样本 | 魔数 | 容器 |
|---|---|---|
| `newfile.dps` | `d0cf11e0` | OLE2（MS-PPT） |
| `rich.dps` | `504b0304` | ZIP/OOXML |

`SaveAs(..., 0)` 对 `.dps` 仍写出 OOXML，与 `.wps` 的行为不同。
读 `.dps` 前必须先看魔数，不能假定 OLE2。

### `.et` 的 L3 原地写入（已验证）

`rich.et` 的 `Workbook` 流 16,429 字节、33 个扇区，其余三个流走迷你流。
定位链路与 `.wps` 完全一致，无需改动。

改写 SST 字符串 `Header` → `HDR001`（等长）：

| 项目 | 结果 |
|---|---|
| 文件大小 | 20,992 → 20,992（不变） |
| 差异字节 | 5 个，区间 `0x42C2..0x42CA` |
| 差异位置 | 仅落在 SST 字符串 |
| WPS 打开 | `A1=[HDR001]`、`A7=[205]`（公式）、7 行 × 4 列，无修复提示 |

公式 `=SUM(A2:A6)` 的计算结果 205 与合并单元格、边框全部保留，
说明写入只触及目标字符串。

### BIFF8 记录结构（`rich.et`，366 条）

| 记录 | 次数 | 说明 |
|---|---|---|
| `0x087d` | 52 | 非标准 |
| `0x0293` | 49 | WPS 专有 |
| `0x0892` | 42 | 非标准 |
| `0x0031` | 24 | 字体 |
| `0x088d` | 17 | 非标准 |
| `0x0890` | 17 | 非标准 |
| `0x041e` | 12 | 非标准 |
| `0x00e0` | 66 | `XF`（标准） |
| `0x0160` / `0x020b` / `0x0225` / `0x0200` / `0x023e` | 各 1 | WPS 专有 |

标准记录（`XF`、`SST`、`LABELSST`、`FORMULA`、`ROW`、`MERGEDCELLS`、
`BOUNDSHEET`、`WINDOW1`、`COUNTRY`、`CODEPAGE`）只占少数，其余全是
WPS 自己的扩展——这是「WPS 与 MS-XLS 不完全兼容」的直接证据。

### 6. 文件末尾扇区可能被截断

`vlong.wps` 长 413,226 字节，不是 512 的整数倍，最后一个扇区
（806）起始于 `0x64E00`，只实际存在 42 字节。

定位扇区链时**只要求扇区起点在文件内**，不能要求「起点 + 512 在文件内」，
否则 786 个扇区的 `WordDocument` 流会被判越界。拷贝循环本来就按文件末尾
截断。

### L3 的长度约束

`set_text_in_place` 要求替换文本与原文本的 UTF-16 单元数相同，因为片段表、
FKP 页、`ccpText` 都不动。长度变化请走 L2 的 `set_text`。

## 逆向发现

这些是让 L3 成立的关键事实，全部来自 WPS 自身写出的文件实测。

### 1. `isect` 是迷你流槽位号，不是扇区号

WPS 给 `WpsCustomData`（56 字节）记录 `isect=14`，实际位置在
`root + 14 × 64 = 0xB80`。按扇区号解析永远定位不到。

### 2. 迷你流映射公式

```
绝对偏移 = root_sector[slot × 64 / 512] + (slot × 64 % 512)
```

`root` 自身是 512 字节扇区的链，槽位跨扇区时按上式拆分。

### 3. 目录链可跨多个扇区

目录扇区由 FAT 链串联，必须遍历完整链。`wps_97.wps` 的目录链是
`1 → 5`，只读第一个扇区会漏掉 `WpsCustomData` 等条目。

### 4. 槽位大小固定，不是「下一偏移减当前」

迷你流是连续内存区，两个相邻槽位可能相差 `0x240`，但每槽只有 64 字节。
按差值计算会越界，把 `0Table` 的扇区覆盖掉。

| 流大小 | 槽位粒度 |
|---|---|
| < 4096 字节 | 64 字节（迷你流） |
| ≥ 4096 字节 | 512 字节（普通扇区） |

### 5. 必须先定位全部流，再写入

边定位边写时，前一个流的写入会破坏后续流的目录定位。

### 实测数据（`wps_97.wps`）

| 流 | isect | 槽位/扇区 | 起始偏移 | 结束偏移 |
|---|---|---|---|---|
| `WordDocument` | 15 | 57 | `0xBC0` | `0x1BC0` |
| `0Table` | 72 | 39 | `0x1C00` | `0x2580` |
| `WpsCustomData` | 14 | 1 | `0xB80` | `0xB80` |
| `SummaryInformation` | 0 | 6 | `0x800` | `0x940` |
| `DocumentSummaryInformation` | 6 | 8 | `0x980` | `0xB40` |

`root` 扇区链：`3,4,6,7,8,9,10,11,12,13,14,15,16,17`（14 个扇区，覆盖 7168 字节）

## 模块

| 模块 | 职责 |
|---|---|
| `container.rs` | OLE2 容器；`write`（L2 重建）与 `write_in_place`（L3） |
| `fib.rs` | FIB 解析，含 `ccpText` |
| `piece.rs` | CLX 片段表读写 |
| `record.rs` | 表区域块寻址 |
| `fkp.rs` | FKP 页 + `PlcfBteChpx` / `PlcfBtePapx` |
| `doc.rs` | 文档层：`set_text` / `set_text_in_place` |

## 写入链路（L2 变长文本，6 处缺一不可）

| 序 | 位置 | 字段 |
|---|---|---|
| 1 | `WordDocument` 文本区 | `fcMin` 处的 UTF-16LE 字节 |
| 2 | `0Table` CLX | `fcClx` / `lcbClx` |
| 3 | FIB `0x18` | `fcMin` |
| 4 | FIB `0x1C` | `fcMac` |
| 5 | FIB `0x4C` | `ccpText`（UTF-16 码元数） |
| 6 | `PlcfBteChpx` + `PlcfBtePapx` | **两个 FKP 页都要更新** |

FKP 页位于 `WordDocument` 流（`pn × 512`），不在 `0Table` 流。
只更新 CHPX 页会导致 WPS 丢掉最后一个字符。

## 读取链路（三个实测修正）

### 1. CHPX 的 `cb` 在 `rgb * 2`

`rgb[i]` 是**从页首起算的 2 字节单位偏移**，`cb` 就在 `rgb * 2`。

`sprm3_bold.wps` 页 5：`rgb = [247, 239]`，`page[478] = 0x0f`，
`page[479..] = 35 08 01 6f 28 01 6e 48 04 08 74 48 04 08`，共 15 字节，
与 `cb` 相符。

写成 `rgb * 2 - 1` 会落在零字节上，`cb = 0`，**所有字符级属性被静默丢弃**
（粗体、斜体、字号、颜色、字体全部失效），且不报错。

### 2. `sprmPItap` 是 4 字节操作数

`0x6649` 的 `spra = 3`，即 4 字节。`tbl_plain.wps` 的 run 2：
`16 24 01 | 17 24 01 | 49 66 01 00 00 00 | 3a 56 ...`，
下一个 `sprm`（`0x563A`）正好在 4 字节之后。

按 2 字节读会留下 `00 00`，解析成 `0x0000`，整个记录被截断。

### 3. 记录在 `sprm` 操作数中间结束 = 操作数被省略

WPS 会只写操作码就结束记录，读者应把操作数当作**缺省**，而不是报截断。

- `sprm8_spacebefore.wps` / `sprm8_spaceafter.wps` 的 PAPX 就是 `13 a4` / `14 a4`
- `sprm8_indleft.wps` 以 `5e 84` 结尾（无操作数），而 `complex2.wps` 是 `5e 84 90 01`

早期实现直接拒绝，导致这些样本全部打不开。

## 自动测试：跑全部样本

上面三条都是被真实样本逼出来的。改 `sprm` 解析时**必须跑全量样本**，
只对一个样本调通就提交，会在别的样本上退回。

```bash
WPS_SAMPLES=/path/to/wps-samples cargo test --test samples
```

`tests/samples.rs` 做两件事：

1. **每个样本都能打开**（205 个 `.wps`）
2. **每个 PAPX 都能被 `sprm::parse` 解完**（857 个 run）

`WPS_SAMPLES` 未设置时测试跳过，所以没有样本目录的 checkout 也能编译。

改法固定为：**先记录基线失败数 → 改一处 → 跑全量 → 数字降了才保留，升了立刻回退**。
`0x6649` 的 2 字节和 4 字节两种读法就是这样分辨出来的：2 字节读法让失败数
从 146 升到 305，4 字节读法归零。

## 示例

```bash
cargo run --example probe     -- <file.wps>          # 打印流与 FIB
cargo run --example dump      -- <file.wps>          # 打印 FIB 与片段表
cargo run --example roundtrip -- <in.wps> <out.wps>  # L2 往返
cargo run --example inplace   -- <in.wps> <out.wps>  # 等长替换
cargo run --example l3        -- <in.wps> <out.wps>  # L3 字节级验证
cargo run --example locate    -- <file.wps>          # 定位每个流
cargo run --example apply_diag -- <in.wps> <out.wps> # 原地写入诊断
```

## 兼容性边界

WPS 的 `.wps` 基于 OLE2 + MS-DOC，但**不是**完全兼容：

- 8 种专有记录（`0x0293`、`0x0160`、`0x01AE`、`0x020B`、`0x0225`、`0x0200`、`0x023E`、`0x0862`）
- `WpsCustomData` 专有流
- 自定义 `nFib` 值

二进制保真编辑按原文件字节导出，OOXML 入口可以传递原包。专有样式的解释和
页面渲染覆盖率需要按实际样本验证。

## 参考

- 完整逆向分析：[WPS专有格式逆向分析.md](../wps-reverse/WPS专有格式逆向分析.md)
- 格式规范：[MS-CFB](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb/)、[MS-DOC](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-doc/)
