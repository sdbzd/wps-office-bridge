# WPS 桌面保真验收：表格写回与页脚

本页是**实际使用 Windows WPS 文字验收的操作规程**。自动测试只准备、验证输入，
不会打开 WPS，不代表桌面对照通过。使用项目固定的公开模板，不使用工作文件，不把
PDF 或截图上传到公共仓库。不要运行宏、打开嵌入对象或刷新外部数据。

## 生成可重复的对照文件

在 Windows PowerShell、仓库根目录执行。需要 Git、Rust 和 Python 3.12+。
若已按 [接入文档](INTEGRATION.md) 校验原生样本，可直接使用已有目录。
该流程只运行测试，不做 Release 构建。生成结果只存在操作者明确指定的新目录。

```powershell
$sampleDir = Join-Path $env:TEMP 'wps-bridge-verified-samples'
$env:WPSIO_NATIVE_SAMPLES = $sampleDir
$env:WPSIO_VISUAL_CASES_OUT = Join-Path $env:TEMP ('wps-bridge-visual-' + [guid]::NewGuid())
python scripts/prepare_writer_samples.py tests/native_wps_samples.tsv $sampleDir
if ($LASTEXITCODE -ne 0) { throw '源文件校验未通过' }
cargo test --locked --test native_table_geometry_edits native_desktop_comparison_inputs_are_controlled -- --ignored --exact
if ($LASTEXITCODE -ne 0) { throw '对照输入生成失败' }
git rev-parse HEAD
Get-ChildItem $env:WPSIO_VISUAL_CASES_OUT -Filter *.wps | Get-FileHash -Algorithm SHA256
```

记录 Windows 与 WPS 版本、Bridge 提交、字体及替换、纸张和 PDF 导出设置。
同一轮使用同一台电脑、同一套字体和导出选项。保留源件，只读打开；如需 WPS 另存，
必须另起文件名。处理完后可清除两个环境变量。

## 第一轮验收

| 对照 | 操作 | 通过口径 |
| --- | --- | --- |
| A．原样文件 / Bridge 无修改文件 | 用同一版本 WPS 打开 `table-original.wps` 与 `table-bridge-noop.wps`，分别导出 PDF | 身份检查是 SHA-256 相同；另记录 WPS 能否稳定打开、页数和页图是否一致。只验证 WPS 原样重开，不代表 Bridge 或 WordCraft 能渲染。 |
| B．表格定点写回 | 打开 `table-bridge-left-padding-216.wps`。找首个表格第一行，查看单元格左边距、文本起始位置；与原件对照。 | 左边距由 108 变为 216 twip（约 1.91 → 3.81 mm）；右边距、其他行或表的属性及浮动定位不应误改。允许目标行因内容重新换行而带来后续布局差异，但必须记录第一个变化位置并判断是否由目标编辑导致。 |
| C．页脚对照 | 打开 `footer-original.wps` 与 `footer-bridge-noop.wps`。选实际有页脚的页面并导出 PDF。 | 同一版本 WPS 重开时，图形出现的页面、位置、裁切与页码相同。测试库里的模拟页号不是 WPS 实际页号。 |
| D．对照另一排版引擎（仅已有可运行版本） | 用相同输入在 WordCraft 打开，记录实际版本，导出同样页面。 | 与 A/C 的 WPS 参考逐页比对，核对页数、表格边界、行断点、页脚图形位置。没有可运行版本就单独记为未执行，不以 WPS 自身重开代替。 |

PDF 的创建时间等元数据可不同，不能按整个 PDF 字节判视觉一致。可在同一 PDF 查看器用
固定缩放并排比较；要做像素对照，应使用同一工具、DPI 和色彩设置。记录文件名、页码、
第一个差异位置及可复现条件。发生字体替换、找不到参考原件或无法导出时，该项标为阻塞，
而不是通过。仅将已执行且有证据的结论回填 [样式回归清单](STYLE_MATRIX.md)。

记录示例（表头，不是本轮实测结果）：

```text
用例 | 样本 SHA-256 | Bridge 提交 | WPS 版本 | 字体/打印设置 | 页码/差异 | 通过/失败/未验 | 证据位置
```

## 公开 WPS/PDF 配对

使用原始发布页给出的文件，不用第三方转换器或改后缀的文件。固定附件的
SHA-256，防止发布方换件后把版本差异误作 Bridge 回归。PDF 的创建者是
WPS，只能确定参考的渲染来源，不保证附件从未单独修改。

| 发布页 | 参考 PDF | 可用证据 |
| --- | --- | --- |
| [发改委《十四五》规划纲要](https://www.ndrc.gov.cn/xxgk/zcfb/ghwb/202103/t20210323_1270124_ext.html) | 147 页，WPS Office 专业版 | 目录、罗马数字页码、分节、大图和跨页表格。先看 PDF 物理第 36–37 页（印刷页码 31–32）。 |
| [黄石市生态环境局 10 页公文](https://www.huangshi.gov.cn/index_2018/sjkgj/gfxsjk/202502/t20250213_1192988.html) | 10 页，WPS 文字，可提取文字 | 适合评估中文段落、换行和分页；这一份附件不含实际表格。 |
| [黄石市 3 页公文](https://www.huangshi.gov.cn/xxxgk/2020_zc/2020_gfxwj/202511/t20251125_1282751.html) | 3 页，整页图像，生成工具未标明 | 可用于红头等外观对照，不能作为自动文本或精确字体参考。 |

第一组 WPS 的 SHA-256 为
`af4399fe7afdd0bb81a85e13a745fa67e3026618327cb3b5c2b5f193a302cfd4`，
PDF 的 SHA-256 为
`fe7642827ef37e0eba2297116cb9ec92131bb01c68166addb76ead0f285ab6ba`。
WPS 约 45 MiB，单列可选回归，不加入常规小样本下载。核对哈希后，设置
`WPSIO_LARGE_NATIVE_WPS` 指向原件并执行
`cargo test --locked --test native_large_wps -- --ignored`，以验证直接读入、
17 个节、20 个表格及无修改逐字节导出。兼容读取不会修改原始扇区标记，
且不支持对这类原文件执行原地编辑。上述结果不是 WordCraft 或 WPS 桌面视觉验收；
要做视觉验收，仍须用待测引擎输出 PDF，与同源文件逐页比较。

### 将目录缺失固定成回归测试

先在待测引擎中打开同一份公开原生 WPS 并导出候选 PDF。保存上文固定的
官方 PDF，用 Python 3.12+ 和 Poppler 的 `pdftotext` 运行：

```powershell
python scripts/compare_writer_toc_pdf.py ndrc-reference.pdf ndrc-candidate.pdf
```

检查物理页 2–5 的目录标题、按页条目顺序（22/26/26/10，共 84 条）、缓存页码和
罗马页脚。保留标题标点，不要求点线字符的数量或空白间距相同。脚本退出 0
表示这一段的取字结构相同，1 表示不同，2 表示无法检查（例如参考哈希变了或没有
可用的 Poppler）。输出给出每页条目数和首个不同的物理页。此检查不检验字体、
坐标、图形或全文页数；同样不能代替 WPS 桌面验收。

### 黄石公文的行网格对照

使用清单中的 `huangshi-grid.wps`，配套官方 10 页 PDF 的 SHA-256 为
`4533ba90c2a6d87eaa82f81e95dec71c2579577a7da9fae7041dfb78db81499f`。
原件唯一分节是仅行网格、行节距 312 twip（15.60 pt），正文中没有显式
段落或字符网格覆盖。二进制段落 `0x2447` 是 Bool8，不应与字符级
`0x0868` 或表格兼容项混为一谈。已有段落格式可用
`BinaryFormatting::paragraph_grid_override()` 分辨明确开、关及没有覆盖。

保持相同的源文件、引擎和字体，用只改变文档网格的候选与未传网格版本对照。
隔离测试里，仅恢复原网格后，黄石样本由 8 页回到 10 页，前两页典型
正文行距从约 23.17 pt 回到 31.20 pt（两个网格节距），符合官方 PDF 的
对应测量。但第 2 页开始行断点和部分文字坐标仍不同，不能算整份版式通过。
不要为了得到相同页数改写原文件或全局增大行距。

### 黄石另一份公文的标点对照

用清单中的 `huangshi-typography.wps` 及[发布页](https://www.huangshi.gov.cn/xxxgk/2020_zc/2020_gfxwj/202604/t20260421_1322212.html)的两个固定版式附件：

- 六页 PDF `W020260421350546227318.pdf`（SHA-256 `6aeefd5ce2039a51b4c6f75f6564bd715ad92d51a4226a1e4a93422557675906`）。
- 六页 OFD `W020260421350545965621.ofd`（SHA-256 `1034a50dd0981bd1a022f7c63a62962477a6946ce0329e1d0f3271b23fc16227`）。只读其页内容 XML，不需要安装或提取附件字体。

查物理第 1 页：收件单位首行结束于“管委会，”；下一段首行结束于“年）》”，
续行从“已经市人民政府同意”开始。这两个断点在 PDF 和 OFD 都能核实。OFD
第二个断点附近的“）”到“》”字位相差约 10.8 pt，不能视为独立应用
等宽字进后得到的 16 pt，也不能把这个差值写成通用算法。

原件 CP 51/103 段落允许行尾悬挂、关闭行首紧排。文档级 DopTypography
存储“仅压缩标点”且关闭标点字距调整；另一份 10 页黄石样本没有压缩，却
明确开启标点字距调整。六页原件的两个网格相关兼容位均置位，固定版式仍显示
上述断点，不能单凭位值断言 WPS 在仅行网格下如何处理。参见
[MS-DOC DopTypography](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/d6676a31-1afb-40c8-a5c1-745f4e632c87)
和 [Copts](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/93788691-b8f0-44a8-8fee-a8d6491dc0c4)。

在同一套字体、页面尺寸和网格下，分别比较原版、仅悬挂、仅压缩、两者均启用，
保留明确禁用和普通汉字的对照。已有隔离结果仅恢复收件单位首行；下一段仍多
一行，候选仍七页。上述读回测试和坐标对照不是桌面验收。

#### 页码文字与页码位置单独验收

同一六页样本只有默认页脚，页码在锚定到页脚的外侧浮动文本框（形状 2051），
不是为奇偶页分别存的两个页脚。文本框缓存字段是 `PAGE \* MERGEFORMAT`，
内容为 `- 1 -`；实际应按节的 `numberInDash` 格式重算当前页号，不能把缓存
数字 1 重复画到每一页。官方 PDF 的第 1–6 页皆有两侧短横线，奇数页靠右、
偶数页靠左。请同时核对页码格式、实际页号和排布；三个结论应分开记录。

隔离测试将源文件的节页码格式传给渲染模型后，候选 PDF 的每页数字仍递增，并恢复
两侧短横线；无需编辑 PAGE 指令或修改缓存。其字体仍为约 9 pt（参考约 14.05 pt），
第 1 页页码文字基线约 710.9 pt（参考约 730.0 pt），横向位置也不同。此结果只
证明页码文字的修复路径，不代表页脚位置或 WPS 桌面视觉通过。

#### 页脚发布单位换行与正文底界单独验收

原件发布单位为右端对齐段：CP 2925 起是浮动线锚、浅色占位 `X`、
九个汉字和五个尾随空格。CP 2927 同时存左缩进 22.80 字/4788 twip，
首行缩进 20.00 字/6400 twip（两个 twip 操作码写同值）。应保留这些读回
证据，不从这份原件推断所有文档的单位优先级，也不删除尾随空格。

固定字体、文档网格和源字节做隔离对照：初始候选把“布”移到下一行，
物理第 2 页正文底界约 698.86 pt。只去掉五个尾随空格不改变分行；
只对测试模型禁用字数制缩进后，发布单位九字到同一行，底界升到
719.13 pt，但全文仍七页且发布单位横向仍偏右。只去掉测试模型的左缩进
可得到六页，但第 3 页开头和官方不同，页码纵向也不同，不能作为修复。
官方 PDF 物理第 2 页发布单位应单行，文字坐标约 x=360.0–486.5 pt、
基线 y=769.1 pt；还要检查页脚没有挤掉应在第 2 页的最后一行正文。

#### 同模板的三页图像版页脚对照

[三页黄石公文](https://www.huangshi.gov.cn/xxxgk/2020_zc/2020_gfxwj/202511/t20251125_1282751.html)
的官方 PDF 虽然没有可提取文字，仍可检验页脚几何。将附件保存为
`huangshi.pdf`（SHA-256 `3af56efaaab549e0a29e0a853f8f36c7ea315cb8b9e5f547c35ab255dd2e3ccb`），
从同页 WPS 附件导出候选 PDF 后在本地运行（需要 Poppler 的 `pdftoppm`）：

```powershell
python scripts/compare_writer_footer_raster.py huangshi.pdf candidate.pdf
```

工具逐页检查蓝色页脚横线和其下文字色块的数量、位置及范围，按 144 DPI
光栅测量，边缘容差 1 pt。退出码 0 为匹配，1 为几何差异，2 为参考哈希、
PDF 或工具错误。不检查候选总页数、文字内容、字形或 WPS 桌面保真。
官方自比较三页全过；标准候选及仅切换缩进的诊断候选均未过。后者可使发布
单位回到单行、横线高度接近官方，但文字色块右缘仍多出约 34.5 pt。
