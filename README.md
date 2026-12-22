# wpsio

**wpsio** 是独立的、面向 WPS 文字原生 `.wps` 文件的 Rust 库，提供结构读取、局部保真编辑和分页布局接口。Rust crate 名为 `wpsio`，可作为 Wordcraft 的独立依赖。

## 工程目标：100% 全格式兼容

以结构、样式、分页、目录、表格和源数据保真为重点，逐项验证兼容性，不能将未验证的格式宣称为已达到 100%。wpsio 是独立开源项目，文档格式名称仅说明兼容范围，不代表官方背书。

[下载 Windows WordCraft 集成测试版](https://github.com/sdbzd/wps-office-bridge/releases) · [开发者接入](INTEGRATION.md)

## 支持范围

| 能力 | 当前支持 |
|---|---|
| 读取 | 正文、字体、段落与字符样式、表格、分节、页眉页脚、书签、脚注尾注和浮动对象 |
| 写回 | 原样导出及受支持的定长局部修改，保留未改动数据和 WPS 专有流 |
| 排版 | 基于实测内容的分栏、脚注、跨页表格、浮动对象定位及文字环绕 |
| 格式识别 | 按文件内容识别原生二进制 Writer 和 OOXML，并保留原始 OOXML 包 |

分页接口接收 Wordcraft 等调用方提供的字形和行高测量。支持范围和仍待验证的 WPS 版式见 [接入说明](INTEGRATION.md)。

## 快速开始

需要 Rust 1.95 或更新版本。从本地源码接入时，在应用的 `Cargo.toml` 中加入

```toml
[dependencies]
wpsio = { path = "../wps-office-bridge" }
```

读取并原样导出一个原生二进制文件

```rust
use wpsio::WriterSource;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = std::fs::read("input.wps")?;

    match WriterSource::from_bytes(&input)? {
        WriterSource::Binary(writer) => {
            let doc = writer.document();
            println!("{}", doc.text);
            println!("表格数量 {}", doc.table_structure()?.len());
            std::fs::write("output.wps", writer.to_bytes()?.as_ref())?;
        }
        WriterSource::Ooxml { package, .. } => {
            std::fs::write("output.wps", package)?;
        }
    }

    Ok(())
}
```

需要局部编辑时，使用 `BinaryWriter::replace_text_range` 并传入 UTF-16 范围。支持的编辑需要保留原有结构，包括文本长度和控制字符。

## GitHub 构建下载

打开 [GitHub Actions 的 CI](https://github.com/sdbzd/wps-office-bridge/actions/workflows/ci.yml)，
选择对应的 main 提交，构建成功后在 **Artifacts** 下载：

- `wpsio-cargo-source`：已通过 Cargo 验包的源码，可按接入文档集成到 Wordcraft。
- `wpsio-release-Windows-X64`：Windows x64 MSVC 优化 Rust 库和编译器信息，不是安装程序。

## 验证

[WPS 样式与版式回归清单](STYLE_MATRIX.md) 按编号记录读、写、布局、WPS 桌面验收和防回退测试。

```bash
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
```

[真实 Writer 样本工作流](https://github.com/sdbzd/wps-office-bridge/actions/workflows/writer-samples.yml)
也在 Windows 上运行，独立于默认 CI，可手动触发并按周复测。每个样本先校验 SHA-256；源站不可达或
文件变化会使对应套件失败，不会把缺样本算作通过。工作流不发布样本，不包含 WPS
桌面回读和首字下沉专项验收。

[公开原生 WPS 样本清单](tests/native_wps_samples.tsv) 记录了 32 份文件的来源和校验值。按清单准备文件后，可运行原样往返、结构解析和专项布局检查。

```bash
WPSIO_NATIVE_SAMPLES=/path/to/native-wps \
  cargo test --locked --test native_wps --test native_document_grid \
    --test header_floats --test native_note_numbering \
    --test native_table_geometry_edits -- --ignored
```

首字下沉写回有独立的真实样本验收入口。请使用 WPS Writer 实际保存的二进制
`.wps`（不是换扩展名的 DOCX），其中已有直接设置的首字下沉。指定该段落
结束标记从 0 开始的 UTF-16 位置（CP），不是首字所在位置：

```bash
WPSIO_DROP_CAP_SAMPLE=/path/to/drop-cap.wps WPSIO_DROP_CAP_CP=42 \
  cargo test --locked --test native_drop_cap -- --ignored
```

检查修改行数只改动一个字节，重新打开后新设置生效，再改回原行数能够恢复为
逐字节相同的文件。此测试不代替 WPS Desktop 的打开与视觉对照。

[Wordcraft 接入与保真清单](INTEGRATION.md) · [文件格式实测记录](FORMAT_NOTES.md)

## 许可证

本项目采用 [MIT 许可证](LICENSE-MIT)。第三方组件仍适用各自的许可证。
