# WPSIO — WPS / DOC / DOCX 文档兼容工具

**让旧版文字文档重新可读、可编辑、可迁移。**

**Open-source Rust document parser and converter for WPS, DOC and DOCX.** Open legacy word-processing files, preserve document structure and edit them through WordCraft on Windows. Save imported documents as DOCX without replacing the original.

[下载 Windows x64 测试版](https://github.com/sdbzd/wps-office-bridge/releases/tag/wordcraft-wpsio-test.9) · [文件样式与版式清单](STYLE_MATRIX.md) · [开发者文档](INTEGRATION.md) · [问题反馈](https://github.com/sdbzd/wps-office-bridge/issues)

## WPSIO 能做什么？

WPSIO 是一个独立的开源 Rust 文档兼容库，也是 WordCraft 桌面编辑器的原生文字文档导入组件。适用于文档迁移、历史档案整理和办公软件开发，不依赖安装原办公软件才能读取文件。

- **旧文档转 DOCX：** 在 WordCraft 中打开常见二进制 .wps / .doc 文档，编辑后另存为 DOCX。
- **结构解析：** 读取正文、字体、字符和段落样式、表格、分节、页眉页脚、书签、目录、脚注尾注及浮动对象。
- **中文文档：** 持续完善中西文字体、语言属性、字距和标点、行距、页面及表格版式。
- **Rust API：** 按文件内容识别 CFB 和 OOXML 容器，提供结构读取、受支持范围内的局部编辑与原样导出接口。

目标是尽可能完整保留常见文档内容、样式、版式和可编辑性。各功能的支持范围及限制见 [文件样式与版式清单](STYLE_MATRIX.md)。

## 立即下载 · Windows

当前公开测试版：**WordCraft + WPSIO Test.9**，Windows x64，免安装。

- [下载 ZIP（约 115 MB）](https://github.com/sdbzd/wps-office-bridge/releases/download/wordcraft-wpsio-test.9/wordcraft-wpsio-test.9-windows-x64.zip)
- [SHA-256 校验值](https://github.com/sdbzd/wps-office-bridge/releases/download/wordcraft-wpsio-test.9/SHA256SUMS.txt)
- [所有版本及更新说明](https://github.com/sdbzd/wps-office-bridge/releases)

解压到独立目录，启动 `wordcraft.exe`，打开文档副本，编辑后选择「另存为」DOCX。压缩包也包含 `wordcraft-cli.exe`，适合命令行检查和转换。

这是集成测试版，不是正式稳定版或 WordCraft 官方发行版。WordCraft 0.22 集成正在构建验证，尚未发布。

## 支持的文字文档

| 格式 | 当前用途 |
| --- | --- |
| .wps / .wpt | 识别及读取常见二进制文字文档；集成版支持范围以文件实际内部格式为准 |
| .doc / .dot | 兼容常见旧版二进制 Word 文字文档 |
| .docx / .dotx | OOXML 文字文档读取、编辑及保存；可识别采用 OOXML 容器的同类文档 |
| .et / .xls / .ppt 等 | 可识别部分电子表格、演示文稿容器，不等于提供编辑或转换 |

相同扩展名可能对应不同内部格式，WPSIO 按内容而不是扩展名解析。复杂版式、字体替换、专有记录、早期或加密格式可能存在差异或不支持。请保留原件，不承诺原生 WPS 任意结构写回或全部文件像素级一致。

## Rust 开发者快速开始

需要 Rust 1.95 或更新版本。源码目录相邻时，在应用的 `Cargo.toml` 加入：

```toml
[dependencies]
wpsio = { path = "../wps-office-bridge" }
```

读取文件、打印正文及表格数量，并将未编辑的输入导出到新文件：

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

`BinaryWriter::replace_text_range` 支持受限 UTF-16 等长局部替换，不是任意结构增删接口。此示例是原样导出，并非 DOCX 转换。应用接入、OOXML、结构与布局 API 见 [INTEGRATION.md](INTEGRATION.md)。

在源码目录运行：

```bash
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
```

## English

**WPSIO** is an independent Rust library and Windows WordCraft integration for opening legacy WPS and Word documents, parsing binary document structure, and working with OOXML. Typical uses include WPS-to-DOCX document conversion, office document migration, and structured document processing.

- **Windows users:** download the portable [Test.9 build](https://github.com/sdbzd/wps-office-bridge/releases/tag/wordcraft-wpsio-test.9), extract it, open a copy in WordCraft, and save as DOCX.
- **Rust developers:** see the [API integration guide](INTEGRATION.md) and [document compatibility matrix](STYLE_MATRIX.md).
- **Limitations:** supported features depend on the document format and actual file contents. Full layout equivalence, unsupported proprietary formats, and arbitrary native WPS editing are not guaranteed.

## 反馈与参与

欢迎在 [Issues](https://github.com/sdbzd/wps-office-bridge/issues) 提交系统、版本、复现步骤及实际结果。请只使用可合法分享、已脱敏的内容，勿上传客户原件、账号或未获授权的素材。

## License / 许可证

WPSIO 自研代码采用 [MIT](LICENSE-MIT) 许可。集成版的第三方组件保留各自许可证及必要版权声明。

WPS、WordCraft、Microsoft Word 等名称仅用于说明适用格式和接入环境，本项目为独立开发，不表示与相关厂商存在授权、关联或官方背书。
