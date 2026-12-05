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
