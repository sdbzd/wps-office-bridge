<div align="center">

# wpsio

**让传统文字文档进入现代、可编辑的文档工作流。**  
**A Rust-native bridge for legacy and modern word-processing documents.**

源码库 · 格式解析 · 保真导出 · WordCraft 集成

[下载 Windows 测试版](https://github.com/sdbzd/wps-office-bridge/releases) · [接入文档](INTEGRATION.md) · [兼容性清单](STYLE_MATRIX.md)

MIT

</div>

## 我们的目标：100% 全格式兼容

我们以 **100% 全格式兼容** 为长期工程目标：不仅能打开文件，还要完整保留文档的内容、样式、结构和可编辑性，准确恢复分页、表格、目录、页眉页脚等版式。当前逐项通过真实文档与可复现测试验证，不把尚未通过的功能计入已兼容范围。

**开发版实测亮点：** 一份约 46 MB 的原生公文，经 WordCraft 导入、排版验证保持 147 页、86 个目录锚点；该结果对应特定样本和已验证开发候选，并不代表任意文档都达到相同保真度。最新公开版本以 Releases 说明为准。

## 为什么需要 wpsio？

办公档案、公文和业务模板中，仍有大量二进制文字文档。简单提取纯文本，往往会丢失表格、目录、分节、页眉页脚及格式信息。wpsio 的目标是不把这些信息丢掉，让开发者能在自己的应用中读取、验证、编辑受支持的内容，并为文档迁移提供可靠的基础。

这是一个**独立的开源文档兼容项目**，不是任何办公软件厂商的官方组件。

## 两种使用方式

| 我想做什么 | 推荐方式 |
| --- | --- |
| 打开旧文档、编辑、另存为 DOCX | 在 [GitHub Releases](https://github.com/sdbzd/wps-office-bridge/releases) 选择 **WordCraft + WPSIO** Windows x64 集成测试版 |
| 在自己的 Rust 应用中识别和解析文档 | 使用 `wpsio` Rust 库，见下方快速开始 |
| 检查文档结构、开发迁移与批处理工具 | 使用结构读取和导出接口，按实际样本设定验收标准 |

Windows 集成版采用便携压缩包。下载、解压至独立目录，启动其中的 WordCraft；先打开副本，用「另存为」保存结果，不建议直接覆盖重要原件。测试版本与正式稳定版本的成熟度不同，以对应 Release 说明为准。

## 核心能力

| 能力 | 支持或边界 |
| --- | --- |
| 内容识别 | 按文件内容识别 CFB 二进制文字文档和 OOXML，避免只按扩展名猜测格式 |
| 结构解析 | 正文、字体、段落及字符样式、表格、分节、页眉页脚、书签、脚注尾注与浮动对象 |
| 保真导出 | 尽量保留未编辑区域、未知记录和原始包部件；支持范围内的局部修改 |
| 布局接入 | 分栏、脚注、跨页表格、浮动对象定位和环绕；由调用方提供字体及行高测量 |
| WordCraft 集成 | 为原生文字文档提供导入及可编辑的 DOCX 工作流；独立的 Windows 集成测试版 |

**设计原则：** 按真实结构解析，不以文本重建冒充完整保真；尽量保留未修改的源数据，使用可复现的测试证明确切支持范围。

支持的输入包括旧版二进制 `.wps/.wpt/.doc/.dot` 及 OOXML 文字文档（如 `.docx/.dotx`、使用 OOXML 容器的 `.wps`）。相同扩展名可能对应不同内部格式。表格和演示文稿的格式识别不等于完整编辑支持。

## Rust 快速开始

源码接入需要 Rust 1.95 或更新版本。若源码目录相邻：

```toml
[dependencies]
wpsio = { path = "../wps-office-bridge" }
```

以下例子读取文字文档，并把未编辑的原生输入导出到新文件：

```rust
use wpsio::WriterSource;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::fs::read("input.wps")?;

    match WriterSource::from_bytes(&input)? {
        WriterSource::Binary(writer) => {
            let doc = writer.document();
            println!("{}", doc.text);
            println!("表格数量：{}", doc.table_structure()?.len());
            std::fs::write("output.wps", writer.to_bytes()?.as_ref())?;
        }
        WriterSource::Ooxml { package, .. } => {
            std::fs::write("output.wps", package)?;
        }
    }

    Ok(())
}
```

二进制文档可通过 `BinaryWriter::replace_text_range` 进行受支持的 UTF-16 等长局部替换；不能将它当作任意增删结构的完整编辑器。详细 API、格式边界及 OOXML 接入见 [INTEGRATION.md](INTEGRATION.md)。

## 如何验证兼容性

[Windows CI](https://github.com/sdbzd/wps-office-bridge/actions/workflows/ci.yml) 提供回归测试。另有 [真实文档样本工作流](https://github.com/sdbzd/wps-office-bridge/actions/workflows/writer-samples.yml)，对公开样本先核 SHA-256，再执行格式及结构验证，缺失样本不会记为通过。

```bash
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
```

- [样式与版式支持清单](STYLE_MATRIX.md)
- [桌面保真验收规程](WPS_DESKTOP_ACCEPTANCE.md)
- [公开样本来源和校验值](tests/native_wps_samples.tsv)
- [文件格式研究笔记](FORMAT_NOTES.md)

### 目前的边界

本项目仍在积极开发。字体缺失、历史文件格式、复杂浮动对象、字段及厂商扩展可能影响排版。原样字节往返、结构保留、WordCraft 排版和真实桌面软件视觉对比是不同测试，不承诺所有文档像素级一致。加密文件和部分早期格式暂不适用。在正式档案、司法或高风险业务文档中，请先验证输出并保留原件。

## 反馈与贡献

遇到漏字、错页、表格、目录或样式问题，欢迎在 [Issues](https://github.com/sdbzd/wps-office-bridge/issues) 提报：

1. 操作系统、具体版本及问题所在页；
2. 期望结果和实际结果；
3. 可合法分享的小型脱敏样本或复现步骤。

请勿公开客户原件、个人信息、账号密码或未授权的字体及素材。

## English overview

**wpsio** is an independent Rust library for recognizing, reading and preserving legacy and OOXML word-processing documents. It exposes structured document data, constrained fidelity-preserving editing and layout interfaces for applications such as WordCraft.

- **Desktop users:** choose the Windows x64 WordCraft + WPSIO integration test release on [Releases](https://github.com/sdbzd/wps-office-bridge/releases).
- **Developers:** integrate the Rust crate using [INTEGRATION.md](INTEGRATION.md).
- **Validation:** separate byte round-trip, structural fidelity, layout and desktop acceptance tests; full visual equivalence is not guaranteed.

WPS、WordCraft 和 Microsoft Word 等名称只用于说明兼容格式、接入和验证环境。项目独立开发，不表示与相关产品厂商存在授权、合作或官方背书关系。第三方组件保留其原有许可证及必要声明。

## License / 许可证

本项目自研代码按 [MIT](LICENSE-MIT) 许可开放。集成版中的第三方组件继续遵守各自许可证及必要的版权声明。
