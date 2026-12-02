# 集成指南

本 crate 设计为可被其他 Rust 项目直接引用。本文说明如何把它接入
wordcraft 以及其它办公文档工具。

## 1. 依赖方式

### 1.1 从 crates.io

```toml
[dependencies]
wpsio = "0.2"
```

### 1.2 从 git

```toml
[dependencies]
wpsio = { git = "https://github.com/wordcraft/wpsio", tag = "v0.2.0" }
```

### 1.3 从本地路径

```toml
[dependencies]
wpsio = { path = "../wpsio" }
```

## 2. 接入 wordcraft

wordcraft 的 `crates/docbin` 基于 `craft-cfb`（`craft-libs` 的 path crate）。
`wpsio` 当前依赖发布版 `cfb`，两者是同一 [MS-CFB] 格式。

### 2.1 替换容器依赖

在 `wpsio/Cargo.toml` 中把：

```toml
cfb = "0.16"
```

改为：

```toml
cfb = { path = "../craft-libs/craft-cfb" }
```

两者 API 一致，无需改动源码。

### 2.2 作为 workspace 成员

在 wordcraft 的根 `Cargo.toml`：

```toml
[workspace]
members = [
    "crates/docbin",
    "crates/wpsio",
]
```

然后把 `crates/wpsio` 加入 `crates/docbin/Cargo.toml`：

```toml
[dependencies]
wpsio = { path = "../wpsio" }
```

## 3. 常用 API

### 3.1 读取

```rust
use wpsio::WpsDocument;

let doc = WpsDocument::open("input.wps")?;
println!("{}", doc.text);
println!("streams: {}", doc.stream_names().join(", "));
```

### 3.2 L3 等长替换（推荐）

```rust
use wpsio::WpsDocument;

let mut doc = WpsDocument::open("input.wps")?;
doc.set_text_in_place("Hello WPS")?;
doc.to_container().write_in_place("output.wps")?;
```

只改文本字节，其余字节全部保留。表格、图片、超链接、字段、页眉页脚、
脚注、批注全部不动。

### 3.3 L2 变长替换

```rust
use wpsio::WpsDocument;

let mut doc = WpsDocument::open("input.wps")?;
doc.set_text("New text\nSecond line")?;
doc.save("output.wps")?;
```

会重建容器与 CLX，**表格、图片、超链接、字段会丢失**。

### 3.4 容器层

```rust
use wpsio::container;

let image = std::fs::read("input.wps")?;
let offsets = container::locate_stream(&image, "WordDocument");
```

## 4. 关键约束

| 约束 | 说明 |
|---|---|
| `set_text_in_place` 长度 | 必须等于当前文本的 UTF-16 单元数 |
| 长度基准 | 用片段表 `cp_end`，不是 `ccpText`（后者不含页眉页脚等） |
| `.wps` 加解密 | 加密文档（`fEncrypted` 非 0）返回 `WpsError::Encrypted` |
| Word 95 | 返回 `WpsError::Unsupported` |
| 未知记录 | 原样保留，不解析、不重排 |

## 5. 错误处理

```rust
use wpsio::{WpsError, WpsFormatError};

match WpsDocument::open("input.wps") {
    Ok(doc) => { /* ... */ }
    Err(WpsError::Io(e)) => eprintln!("i/o: {e}"),
    Err(WpsError::Encrypted(e)) => eprintln!("encrypted: {e}"),
    Err(WpsError::Unsupported(e)) => eprintln!("unsupported: {e}"),
    Err(WpsError::Format(e)) => eprintln!("format: {e}"),
    Err(WpsError::Write(e)) => eprintln!("write: {e}"),
    Err(WpsError::Container(e)) => eprintln!("container: {e}"),
}
```

## 6. 特性开关

当前 crate 无特性开关。所有依赖均为必需：

| 依赖 | 用途 |
|---|---|
| `thiserror` | 错误类型派生 |
| `log` | 日志 |
| `cfb` | OLE2 容器 |

## 7. 版本策略

| 版本 | 变化 |
|---|---|
| `0.1.0` | L2 读写 |
| `0.2.0` | L3 原地写入；补齐发布元数据与文档 |

遵循语义化版本：`0.x` 阶段次版本号可能含破坏性变更。

## 8. 测试

```bash
cargo test
cargo clippy --all-targets
cargo package --allow-dirty
```

示例程序在 `examples/`：

| 示例 | 用途 |
|---|---|
| `probe` | 打印流与 FIB |
| `dump` | 打印 FIB 与片段表 |
| `locate` | 定位每个流 |
| `l3` | L3 字节级验证 |
| `l3same` | 等长替换 |
| `roundtrip` | L2 往返 |
| `inplace` | 等长替换 |
| `chaindiag` | 扇区链诊断 |
| `apply_diag` | 原地写入诊断 |
