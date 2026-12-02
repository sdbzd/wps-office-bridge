# 接入 Wordcraft

WPSIO 是独立的 Rust crate。Wordcraft 可以在自己的 Writer 文件入口调用
`WriterSource::from_bytes`，再按识别出的实际格式处理二进制文档或 OOXML 原包。
WPS Writer 与 Microsoft Word 写出的同类文档共用这条路径，文件扩展名只用于界面展示。

## Cargo 依赖

源码和 Wordcraft 位于同一个工作区时，按实际目录填写路径。

```toml
[dependencies]
wpsio = { path = "../wpsio" }
```

从 GitHub 引用时，设置为发布仓库和固定的 `rev` 或 tag。WPSIO 自己负责
CFB 和 ZIP 路由，保留自身的 `cfb 0.15` 依赖即可。Cargo 会在版本要求相容时
选择共享依赖。最低 Rust 版本见 `Cargo.toml`。

## 读写入口

```rust,no_run
use std::borrow::Cow;
use wpsio::{WriterSource, WpsError};

fn replace_binary_text(input: &[u8]) -> Result<Cow<'_, [u8]>, WpsError> {
    match WriterSource::from_bytes(input)? {
        WriterSource::Binary(mut writer) => {
            let formatting = writer.document().formatting()?;
            println!("{} character runs", formatting.characters.len());
            writer.replace_text_range(0..5, "Hello")?;
            Ok(Cow::Owned(writer.to_bytes()?.into_owned()))
        }
        WriterSource::Ooxml { package, .. } => {
            // Pass package to Wordcraft's DOCX engine when that engine is available.
            Ok(Cow::Borrowed(package))
        }
    }
}
```

- 二进制 `.wps/.wpt/.doc/.dot` 使用 `BinaryWriter`。通过 `document()`
  读取文本与样式 ID，通过 `formatting()` 读取命名样式、字体和直接格式的
  UTF-16 区间。读取原始样式表、列表、分节等记录时使用
  `table_block(FibRgFcLcb 索引)`。`paragraph_properties()` 可展开外置 PAPX。
- OOXML `.wps/.wpsx/.wptx/.docx/.dotx` 把 `package` 直接传入未来的
  Wordcraft OOXML 引擎。完整输入包含样式、主题、编号、关系、嵌入对象和
  厂商扩展，接入方可以按自己的文档模型解释这些部件。
- `Format::extension()` 返回 WPS 系列的建议扩展名。界面要保留用户选定的
  `.doc` 或 `.docx` 等扩展名时，从应用层保留原文件名。
- 批量检查电子表格、演示文件时可调用 `identify`。Writer 接入入口只接收文字文档。
  加密和旧版 Word 95 二进制文档可能返回 `WpsError`。

## 保真约束

字符位置使用完整片段表的 UTF-16 单元，从 0 开始。片段表可以包含正文之外的
页眉、页脚、脚注和批注。只操作正文时，先用 `document().fib.ccp_text` 限制区间。
从 Rust 字符串选区换算 CP 时应对相应前缀使用 `encode_utf16().count()`。

`BinaryWriter::replace_text_range` 要求等长替换，保留段落、表格、字段、对象
控制码的位置。压缩片段要求替换字符可表示。导出的 CFB 镜像保留原文件布局以及
未知流、记录和样式，变更只落在目标文字字节。此路径适合原文档中的文字修订。
版式计算、样式继承和渲染由接入方负责。

旧的 `WpsDocument::set_text` 是全文重建接口，可能丢失表格、字段与格式。
入口支持读取 OOXML 原包，OOXML 样式编辑由 Wordcraft 的 OOXML 引擎负责。

## 验证

```bash
cargo test --locked --all-targets
cargo test --locked --doc
cargo clippy --locked --all-targets -- -D warnings
WPS_SAMPLES=/path/to/wps-samples cargo test --locked --test samples --test format
```

内置回归覆盖 CFB 3/4、嵌套流、多片段、压缩文本、UTF-16 代理对、样式记录
和 OOXML 模板路由。厂商样式和版本的覆盖率依赖真实 WPS 样本、应用回读和
页面视觉对照。
