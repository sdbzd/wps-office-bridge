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
  `layout_sections()`、`table_rows()` 和 `StyleSheet::inheritance_chain()`
  提供分节属性、表行属性和显式命名样式继承链。
- OOXML `.wps/.wpsx/.wptx/.docx/.dotx` 把 `package` 直接传入未来的
  Wordcraft OOXML 引擎。完整输入包含样式、主题、编号、关系、嵌入对象和
  厂商扩展。直接维护包部件时，将 `package` 传给 `OoxmlWriter::from_bytes`。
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
可调用下述模块整形字形、计算环绕区间和规划分页。接入方负责选字库、测量文字和最终绘制。

旧的 `WpsDocument::set_text` 是全文重建接口，可能丢失表格、字段与格式。
二进制文档可以用 `replace_style_sheet` 写回同尺寸原始样式表，通过
`replace_section_operand` 修改已有定长分节属性，通过
`replace_table_row_operand` 修改已存在的内联表头重复、断行和行高属性。

OOXML 文档可以用 `OoxmlWriter::read_part` 和 `replace_part` 读取和替换现有
部件，或使用 `edit_xml_element` 按命名空间和上下文编辑单个元素。未编辑部件的
本地 ZIP 记录逐字节复制，中央目录调整对应偏移。未编辑的 XML 仍保留原前缀、编码、
空白、注释和未知扩展。

`relationships` 读取包根或指定部件的关系，`content_type` 查询实际内容类型。
`insert_related_part` 原子添加目标部件、关系和内容类型声明。
`remove_related_part` 可删除仅有该入边且没有自己关系部件的目标。
调用方负责更新正文中直接引用的关系 ID，以及正文引用的样式 ID 和编号 ID。
`read_styles` 沿关系读取 Strict 或 Transitional 的命名样式、文档默认属性和
原始 XML，`inheritance_chain` 返回由基样式到派生样式的显式引用链。
[OPC 部件与关系](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/opc/parts-overview) ·
[WordprocessingML 样式](https://learn.microsoft.com/en-us/dotnet/standard/linq/wordprocessingml-document-styles)

## 读取表格结构和有效格式

- OOXML 的 `read_tables(story)` 返回源行、源单元格、逻辑列、横纵合并原点和
  嵌套表格的父单元格。每项 XML 范围对应解码后的部件。
  `splice_table_rows` 可插入、删除或替换直接表行。`merge_table_cells` 可合并
  一个未合并的整单元格矩形，按行序将内容移动到左上角。
  `insert_table_columns` 和 `delete_table_columns` 按逻辑列增删，更新网格、
  略过列和已有跨列单元格。删列会删除完全被覆的单元格及其内容。
  `split_table_cell` 可拆分 gridSpan／vMerge 和独立的旧版 hMerge。
  hMerge 拆分保留各源单元格的内容和格式。列编辑可补齐缺失网格，缺失列宽
  优先采用来源一致的单列单元格宽度，其余保持未指定。插列延续旧式横向合并，
  删列时会提升首个幸存格作为合并起点。
  这条编辑路径要求直接表行和直接单元格。横纵混合的旧式合并仍需单独处理。
  写入前会重新校验合并关系。
- 二进制的 `table_structure()` 返回 UTF-16 单元格文字范围、行列和嵌套关系。
  全表网格由各行 TDefTable 的边界组成，合并解析使用初始 TC80 标志与网格。
  二进制表格的增删和合并写入仍需同步重建片段和格式索引。
  [MS-DOC 表格规则](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/5b45f0e7-7760-4fdb-af88-0146de2feb4c)
- OOXML 的 `resolve_formatting(source, story)` 给出段落、文字和所在单元格的
  有效属性。覆盖文档默认值、表格样式及常用位置条件、编号级别的段落格式、
  命名段落和字符样式、直接格式。显式 `cnfStyle` 可覆盖推导的行、单元格和段落条件。
  普通位置通过表格网格推导，段落条件只作用于文字。编号级联支持 `numStyleLink`、
  `styleLink`、样式绑定的级别和显式级别覆盖，标记格式通过 `numbering_mark` 返回。
  `read_theme_fonts(source)` 读取主题字体和 `themeFontLang`，然后用
  `ThemeFonts::resolve_run(&run.properties)` 得到 ASCII、西文、东亚和复杂文字
  四个字体槽的家族名。`read_theme_colors(source)` 读取调色板及 `clrSchemeMapping`。
  `ThemeColors` 可解析有效文字、边框和底纹的颜色及亮化、暗化，替换或导出时
  原有 XML 仍保留。调色板支持 sRGB、系统缓存值、HSL 和线性 scRGB。
  `ThemeColors::resolve_swatch` 解析 DrawingML 色相、饱和度、亮度、RGB、
  亮化、暗化及透明度等按 XML 顺序应用的变换。其他颜色模型或未支持的变换
  可使用原部件或已保存的文字属性字面值。
  `resolve_table_formatting(source, story)` 返回面向表格布局的整表和行级属性，
  包括直接 `trPr`、表格条件和 `tblPrEx`。结构索引与 `read_tables` 一致。
  [主题颜色映射](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.colorschememapping)
  [主题亮化和暗化](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/8229a077-7fc8-4fba-96cc-c77b6a4fc768)
  [主题字体语言](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.themefontlanguages?view=openxml-3.0.1)
  [WordprocessingML 样式层级](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.runstyle?view=openxml-3.0.1) ·
  [Word 表格样式优先级](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/14452bbe-be4d-4dbb-90e6-3d23ae9361bc)
- 二进制的 `resolve_formatting_at(cp)` 组合显式命名样式、PAPX、CHPX 和 CLX
  片段修饰。段落修饰取段落结束位置，字符修饰取当前字符。可以用
  `piece_modifier_word(cp)` 或 `piece_modifiers(cp)` 查看原始修饰或已解码操作。
  重复查询可先读取 `formatting()`，再调用 `Formatting::resolve_at`。
  `read_numbering()` 读取列表定义及实例覆盖。把某段落的 `BinaryFormatting`
  传给 `BinaryNumbering::resolve`，可获取绑定样式、编号模板、级别、实例起始值、
  是否保留直接缩进，以及级别的段落和标记属性。将列表层并入段落布局由接入方
  处理。`read_binary_table_styles` 可读取标准 MS-DOC 的表格样式记录，
  `BinaryTableStyleSheet::resolve_cell` 按继承关系、表格外观、条带大小和
  单元格位置返回表格、段落和字符三层属性。将选中的层传给
  `Formatting::resolve_at_with_table_style` 可继续结合命名样式和直接文字格式。
  带 WPS 专有 STSH 头的表格样式，以及二进制行列和合并的结构写入仍待实现。
  [MS-DOC 表格样式记录](https://learn.microsoft.com/kk-kz/openspecs/office_file_formats/ms-doc/1bf37486-85c7-469b-a817-6204bbb7ed32)
  [MS-DOC 列表格式](https://learn.microsoft.com/en-au/openspecs/office_file_formats/ms-doc/1a0bc623-211f-44f6-828b-51993f16e586)
  [MS-DOC 属性求值](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/4e918665-c4da-41d8-aed5-615c2e96c216)

## 计算编号标签

- OOXML 用 `resolve_story_formatting(main_part, story_part)` 一次读取段落样式
  和按故事顺序排列的编号标签。使用 XML 范围匹配两者，再用段落的
  `numbering_mark` 取得级别指定的字形属性。编号计数支持独立实例、样式链接、
  起始值覆盖、级别重启、配置的分节重启和法定十进制显示。
  `read_picture_bullets(main_part)` 以编号 ID 提供原始图形和编号部件的资源关系。
  标签后缀和对齐值由版式引擎应用。
  [编号模板](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.leveltext) ·
  [实例起始值](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.startoverridenumberingvalue)
- 二进制先用 `let numbering = document.read_numbering()?;` 保存列表定义，再用
  `let mut counter = numbering.counter();` 创建故事计数器。对故事的每个段落按
  UTF-16 顺序调用 `Formatting::resolve_at`，把结果传给 `counter.push`。
  每个段落只提交一次，进入新的独立故事时创建新计数器。输出包含级别、计数、
  标签、后缀及编号标记属性。多个 LFO 可在同一列表定义下续号或从各自覆盖值开始。
  [MS-DOC 列表计数](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/361e48e1-ae56-4b62-a950-01664b2cc006)
- 已计算格式包括十进制、补零、全宽数字、罗马数字、拉丁字母、常见圈号、
  中文逐位和按位计数、简体大写及繁体大写编号。大写和按千位计数支持至
  999,999。其余本地化及自定义格式保留原始格式与计数，供接入方渲染。
  [Word 编号格式说明](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/ea3612c8-a099-46c3-99a9-93658a30cb01)

## 文字、分页和浮动对象

- `text_layout::shape_line` 接收单一字体并返回设计单位字形。多字体接入用 `FontStack`，
  由 Wordcraft 传入首选字体与备选字体，库按字素选字体、保持混合双向的视觉顺序，
  并把各字体进距和字形偏移统一换算为 EMU。竖排可使用字体的竖排字形和进距。
- `KinsokuRules` 提供常用简体中文禁则和自定义行首、行尾限制，保留硬换行。
  `BinaryFormatting::kinsoku_enabled` 读取段落开关，`read_binary_kinsoku` 提供原生
  WPS 的 DOP 自定义禁则及语言，供调用方按文字语言选择规则。
  `FontStack::fit_line` 使用上述规则和回退字体测量候选行。
  [中文行首行尾禁则](https://www.w3.org/TR/clreq/#prohibition_rules_for_line_start_and_line_end) ·
  [二进制 DOP 东亚排版](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/d6676a31-1afb-40c8-a5c1-745f4e632c87)
- `read_binary_ruby_annotations` 读取二进制 EQ 注音域，返回全局 UTF-16 范围、注音字体、
  字号和提升量。同长度注音可用 `replace_text_range` 编辑。
  `layout_ruby` 用底字和注音各自的字体生成基线位置、整组进距和行高需求。
  `BinaryFormatting::complex_text` 解读双行合一、括号、竖排和组标识。
  `layout_warichu` 把原文字分成两个子行，保留字形源位置并给出括号的坐标。
  Wordcraft 可把这两种组合当作独立行内单元参与测量和绘制。
  [二进制东亚双行格式](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/f52660ac-da70-452b-bcb5-d68febf62ca3)
- `read_page_sections` 和 `read_binary_page_sections` 分别读取 OOXML 和标准
  二进制页面与分栏参数。`page_flow` 从有效段落属性读取段前分页、与下段同页、
  段中不分页和孤行控制。`read_flow_breaks` 与 `read_binary_flow_breaks` 分别读取
  OOXML 和二进制手动分页与分栏符。二进制分节位置从段落流中的手动分页剔除。
  `page_layout::paginate` 输入已测量的行高、段前段后间距和手动换页换栏信息，
  输出页码、分栏和每行坐标。第一个物理页为奇数页。连续分节可在页面几何不变时
  接着排，跨几何变化会开始新页。原生二进制版心应用 DOP 的镜像页边距和顶部装订线。
  `BinaryWriter::set_binding_mode` 可在普通侧边、镜像和顶部装订之间定长切换。
  `SectionLayout::binary_page_number_label` 根据节中的页码格式生成页码文字。
  [二进制文档选项](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/f885b87a-15b3-460e-aecc-213bd17f960e)
- 对原生二进制 `.wps`，使用 `WpsDocument::paginate_binary_paragraphs` 接入已按栏宽测量
  的正文行。它读取 DOP 兼容性标志，在连续分节符前平衡本节的最后一页，支持等宽栏、
  从右到左的栏顺序、段落间距、保持规则及孤行控制。页面版心相同时，下一节可在
  平衡区下方切换栏数。用 `BinaryWriter::set_column_balancing` 写回现有 DOP 标志。
  对不等宽栏，用 `WpsDocument::balance_binary_column_tail`。调用方先确定节末正文范围，
  按各栏实际宽度分别测量同一组完整段落，再传入可用区域的顶部。返回页面中的行坐标和
  下一节起点。该接口在段落边界换栏，保留与下段同页规则，并遵守文档的分栏平衡开关。
  段内跨栏用 `WpsDocument::balance_binary_source_column_tail`。测量回调接收段落索引、
  当前 UTF-16 后缀和栏宽，返回下一条可排的行。换栏时从已消费的 CP 续排，按目标栏宽
  重断行。输出保留各行的源 CP 范围，遵守段中不分页、与下段同页和孤行控制。
  含表格和页底脚注的连续分节可用 `paginate_continuous_blocks_with_footnotes`。
  版心和纸张尺寸一致时，新栏区接在前段最低位置下方。整页模式共用页底预留；
  逐栏模式将已排脚注和分隔符置于旧栏区的下沿，再从其下方开始新栏。
  切换栏宽时，如果旧栏脚注还需续排，先用旧栏宽完成续注，新节再起页。
  放不进剩余区域的整行表格会移页。混合节尾的分栏平衡仍待实现。
- `page_layout::paginate_blocks` 在同一版心内按源顺序排段落和行内表格。
  `MeasuredTableRow::from_binary` 读取原生 WPS 行的重复标题行及禁止跨页断行标记。
  调用方提供横跨各单元格、可断开的测量带高度，包含行高约束、留白和边框。
  输出标明源块、源行、测量带范围、页栏和是否重复的表头。连续首部标题行会在
  有正文空间的续页或续栏重复。超高行按测量带拆分，浮动表格继续走独立定位接口。
  对纵向合并单元格，用 `BinaryTable::position_vertical_merges` 从同一分页结果取得
  各页各栏的可见上下边界、来源行片段、跨页续接标记及重复表头位置。调用方测量
  单元格横向边界，并把合并单元格内容分配到测量带。
  [WPS 重复标题行和跨页断行](https://www.wps.cn/learning/course/detail/id/14381?sid=610)
- `read_floating_anchors` 读取 DrawingML 和 VML 浮动对象。从
  `mc:AlternateContent` 选择可识别的绘图分支，内嵌图形由行测量处理。
  `read_binary_floating_anchors` 读取 DOC/WPS 正文及页眉页脚的 Spa 锚点和 OfficeArt
  轮廓、距离与顺序。调用方提供段落、列、版心或页面的基准矩形，再用 `place` 和
  `float_layout::wrap_line` 计算可排文字的区间。几何使用 EMU，1 缇等于 635 EMU。
  [DrawingML 锚点](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.drawing.wordprocessing.anchor) ·
  [MS-DOC Spa](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/26fcafc0-554b-46bc-aebf-c755276c77a4)
- OOXML 的 `read_floating_tables` 和二进制首行的 `TableRowProperties::floating_position`
  提供浮动表格的定位基准、偏移或对齐、绕排留白和重叠设置。把实测表格宽高与
  基准矩形传给 `FloatingTablePosition::place`，即可和浮动对象共用环绕计算。
  OOXML 按 Word 对 `tblpX` 和 `tblpY` 的兼容约定解码。
  `resolve_float_collisions` 按传入顺序处理同一页的对象碰撞。在允许的纵向范围内
  下移后排对象，连同环绕轮廓与排除区一起移动。无法放置的对象由调用方重选页面。
  `FontStack::fit_wrapped_line` 可在移动后的对象周围重新测量并排列单个横排行带。
  跨页浮动表格用 `FloatingTablePosition::paginate`，传入实测宽度、逐行测量带、
  首锚点纵向基准和各页可用范围。续页从各自可用范围顶部开始，按页重算横向锚点，
  空间充足时重复标题行。返回每页的源行及测量带、文字环绕范围和允许重叠标记。
  原生浮动组合图形用 `read_binary_shape_groups` 读取。把组锚点定位后的矩形传给
  `BinaryShapeGroup::position_members`，即可取得各层子图形按绘制顺序排列的四角坐标。
  `WpsDocument::position_binary_group_wrap` 读取已保存的子图形环绕轮廓，应用各层坐标变换后
  生成可传给排版器的组合轮廓。穿越环绕可保留轮廓之间的空隙。组合图形填充、裁剪和描边由绘制方处理。
- 用 `page_layout::reflow_binary_floats` 迭代原生正文的分页和图形锚点。Wordcraft 提供
  当前分页及锚点 CP 所在的正文行。每轮输出按物理页分组的环绕对象，可传给
  `wrap_line` 或 `FontStack::fit_wrapped_line`，回调据此重新测量、分页和映射 CP。
  结果区分稳定、循环、耗尽轮数及单个对象无法放置。
- 正文图形与浮动表格一起重排时，调用 `page_layout::reflow_binary_tables`。用
  `AnchoredFloatingTable` 传入原生定位、实测表宽和行测量带，并在每轮映射前置段落。
  分页器在宿主换页后重算表格片段、重复表头和环绕范围，必要时增加仅含续表的页。
  固定页对象可用 `FixedPageFloat` 输入。浮动表格按传入顺序避让固定对象及前面的表格，
  然后参与正文图形避让。可用 `fixed_footnote_areas` 把脚注正文和分隔符所占区域作为
  固定障碍传入，每次重排更新障碍。用 `read_binary_page_header_floats` 选取每个物理页生效的
  首页、奇偶页或继承的页眉页脚图形。页面和页边距定位可直接计算，段落、行及字符定位由
  调用方提供实测坐标。定位后的图形也可作为固定对象参与正文排版。
  [OfficeArt 形状容器](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-odraw/16194cb9-b4b0-476c-9678-a6ac1f06b034)
  [OOXML 浮动表格定位](https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/4175e818-958f-4b4f-b6f7-17003f1721b5) ·
  [MS-DOC 表格属性](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/b39a6648-501c-4361-8366-4f042f579469)

- 用 `BinaryRow::direct_cell_vertical_alignment` 读取原生单元格直接垂直对齐（顶端、居中、底端）。
  该接口不计算命名样式。可用 `BinaryWriter::set_binary_cell_vertical_alignment` 修改已有且不被
  单元格范围覆盖的 TC80 记录；用所在行的结束标记 CP 和从 0 开始的源单元格序号定位。
  [TCGRF 单元格属性](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/11bf5b1c-943f-421d-bbf3-39088cd1b8dd)

- 用 `TableRowProperties::direct_modern_borders` 读六个现代直接行边框，使用
  `BinaryRow::direct_modern_cell_border_overrides` 读单元格覆盖。保留自动色和显式 RGB 的区别，
  并区分缺少覆盖和明确取消。两接口不处理旧式边框、样式优先级或共享边界的冲突。
  [现代行边框结构](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/203adfdf-332c-4f4e-b3d9-3a809d4b275b)

- 用 `BinaryFormatting::paragraph_borders` 读取各边的存储属性。现代记录保留颜色、线型、线宽和间距；
  没有记录不同于明确存储无边线。接口不判断相邻段落该不该共用边框。
  [现代边框操作数](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/9f4f8cae-11d9-4873-b0d6-cc8829415433)
- 用 `BinaryFormatting::paragraph_shading` 读取生效的段落底纹。现代记录保留自动色、明确 RGB、图案编号；
  旧记录保留打包值。无记录不同于图案清除或明确白色，不据此推定最终绘制。
  [现代底纹操作数](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/d50c378a-2b85-425f-83a2-0676b946584e)
- 用 `WpsDocument::resolve_paragraph_alignment_at` 读取最后生效的段落对齐。区分物理左右、随文字方向的首尾、
  分散对齐和旧版两端对齐压缩级别。无显式值返回 `None`，不决定绘制时的字符分布。
- 用 `BinaryFormatting::line_spacing` 读取最后生效的固定行距、最小行距或倍数行距，
  倍数按分母 240 精确保留。无显式值返回 `None`；不计算字体度量、网格吸附或分页。
- 用 `BinaryFormatting::custom_tab_stops` 读取有符号位置、自定义对齐和前导符，
  按格式层顺序应用制表位增删。默认等距制表间隔仍由文档 DOP 提供；该函数不绘制制表位。
  [段落制表位增删](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/6ff24fa9-40d8-4b54-93ab-d66a88e9ba5b)

- 用 `BinaryFormatting::character_spacing` 分开读取正负字符间距、水平缩放比例和启用字偶距的最小字号。
  阈值 0 明确禁用字偶距，缩放 100 明确恢复原宽；两者都不同于无记录。此接口不直接改字形。
- 用 `BinaryFormatting::character_position` 分别读取上标、下标、明确恢复普通，以及有符号的半点基线偏移。
  不把基线偏移当成上标/下标，也不按字形推算这些设置如何组合。
- 用 `BinaryFormatting::character_color` 读取有效字体颜色，区分自动色、明确 RGB 和无记录。
  二进制字体颜色的自动值重置上层颜色，不等于明确的黑色；`CharAttr::AutomaticColor` 表示这一重置。
- 用 `BinaryFormatting::character_shading` 读取字符底纹，保留旧式编号、现代自动色和显式 RGB，
  区分无记录；独立于段落底纹、字体颜色和字符高亮。暂不提供写回或渲染。
- 用 `BinaryFormatting::character_underline` 分开读取下划线线型和颜色，区分显式取消、自动色和无记录。
  旧 `CharAttr::Underline(bool)` 保留，复杂线型使用新的读取接口。暂不提供写回或渲染。
- 用 `BinaryFormatting::character_visibility` 在样式继承后分开读取全大写、小型大写和隐藏，
  区分无记录和显式关闭；不改正文、不决定打印时是否显示。原生关闭及二进制 DOC 启用均有回归。
- 用 `BinaryFormatting::character_strike` 读取继承求值后的单线和双线删除线，区分缺省和明确关闭。
  保留单线的 `CharAttr::Strike(bool)`，另用 `CharAttr::DoubleStrike(bool)` 表示双线；不决定排版优先级。
- 用 `BinaryFormatting::character_highlight` 读取字符高亮。区分调色板颜色、明确取消和无记录，
  不把字体颜色或字符底纹混作高亮。
  [字符属性](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/7022285b-9621-42e9-ad4d-4e02c115ef18)

- `read_binary_page_sections` 保留分节文字流向：显式横排投影为 `lrTb`，其他二进制值保留为
  `msotxfl:0xNNNN`，并可读取原始 `text_flow`。横排分页器和栏平衡不会把竖排、旋转或未知方向
  当横排；仍可读取页边界和栏矩形，完整竖排绘制不在此接口范围。
  见 [MS-ODRAW MSOTXFL](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-odraw/7e4ea24f-316d-45d2-aab0-f97b9a6fa49f)。
- 用 `WpsDocument::read_binary_textboxes` 读取正文与页眉文本框的形状编号和全局 UTF-16 区间。
  可复用占位记录不会变成文本框；不解析链接链、组内编辑、水印语义或实际绘制。
  见 [MS-DOC FTXBXS](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/d0a81fe8-f9e8-4130-9233-84732e3d9420)。
- 用 `WpsDocument::read_binary_comments` 读取批注标记位置和批注正文的 UTF-16 范围。
  标记不是被圈选文字的完整区间。接口不读取作者、批注书签、回复、修订或保护，不提供写回。
  见 [MS-DOC 批注](https://learn.microsoft.com/en-us/openspecs/office_file_formats/MS-DOC/486f5a89-fba5-412f-8ac6-1c551654ddcd)。
- 用 `WpsDocument::binary_named_style_metadata` 读取计数样式表中的后续段落样式、链接和快捷标记。
  后续样式编号 0 有效，而链接字段 0 表示没有链接；旧标准记录缺少链接字段时单独返回 `NotStored`。
  不推断默认样式，也不把标准记录的偏移用于早期专有 WPS 样式表。
  见 [MS-DOC StdfBase](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/df0f4654-071d-442f-8563-752d7e0285ef)。
- 用 `SectionLayout::page_borders` 读取物理四边及边框作用页面、前后层级和量距参考。
  存在位置属性不等于有边框，明确设置为无边框也不同于缺少记录；不包含写回、绘制及行号。
  见 [MS-DOC 页边框属性](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/0c78e922-0e27-4e1e-8122-25bb05b4c290)。
- 用 `SectionLayout::document_grid` 读取文档网格模式、行距和字符间距。已有二进制网格操作数
  可通过 `BinaryWriter::set_section_grid_mode`、`set_section_grid_line_pitch` 和
  `set_section_grid_character_pitch_delta` 定长写回。Wordcraft 把已有测量结果和生效的
  网格开关和是否在表格内，传给 `WpsDocument::snap_binary_grid_line_height_emu`；
  它读取节网格与文档的表格不对齐兼容位。若调用方已解析有效网格策略，仍可直接使用
  `BinaryDocumentGrid::snap_line_height_emu`。这两个接口只调整已测行高，不负责字形整形。
  [Copts 表格兼容选项](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/93788691-b8f0-44a8-8fee-a8d6491dc0c4) ·
  [二进制分节网格属性](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/46c3ec54-53ff-4c0a-b0d6-07ad15d2546e)

- `BinaryFormatting::drop_cap` 读取首字下沉或悬挂位置、下沉行数和正文间距。
  `BinaryDropCap::place` 按实测字形宽度和正文行高设置左排或右排的避让范围。
  `BinaryWriter::set_drop_cap` 定长改写已存在的直接首字下沉格式和间距。调用方用段落结束
  标记的 CP 定位，字形整形、首字选取和绘制仍由 Wordcraft 提供。

### 原生二进制 WPS 脚注

- `read_binary_footnotes` 配对正文引用和脚注正文的全局 UTF-16 CP，并区分自动编号和自定义标记。
  `replace_footnote_text` 用相对 CP 做定长替换，保留引用位置和结构字符。
  [二进制脚注引用表](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/3ed81d85-ea74-4790-8579-ab7f8eb651f7) ·
  [二进制脚注正文表](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/b30472e7-569e-4c9c-a8ca-07fd5432f365)
- 用 `paginate_blocks_with_footnotes` 将已测量的脚注绑定到正文段落的行。每页为实际出现的
  脚注及一条分隔线预留空间，引用和脚注可一起移页。输出正文、表格及脚注的页面坐标。
  `paginate_blocks_with_footnote_bands` 支持跨页续注。调用方传入脚注的逐行
  或逐段测量高度，以及普通分隔线与续注分隔线的高度。多栏页面按整页版心宽度
  测量脚注及分隔故事，正文各栏共用页底预留。首段跟随引用，后续片段按
  原顺序排入下一页。同页的正文和表格使用扣除脚注后的空间。输出包含每个片段的
  源测量段范围，调用方可用起始下标判断是否续注。
- `read_binary_footnote_stories` 提供普通分隔符、续注分隔符和续注提示的源范围。
  用 `paginate_blocks_with_footnote_decorations` 传入三种故事的测量高度。
  输出普通分隔线、续注分隔线和续注提示的页坐标。一页仍有脚注内容需要移到后页时，
  续注提示排在本页脚注下方。可在当前页排完的脚注只占用实际所需空间。
  后一栏的引用需要占用前一栏已排满的区域时，分页器将引用及其脚注排到后页。
  `paginate_blocks_with_footnote_layout` 支持 `ColumnBottom` 逐栏页底和 `BeneathText`
  紧随正文。逐栏模式按栏宽测量，各栏独立预留脚注区，续注按阅读顺序进入下一栏；
  紧随正文模式在本页最深的正文行或表格行下面布置脚注。
  `SectionLayout::stored_footnote_layout` 读取已经存储的原生节设置，
  `BinaryWriter::set_section_footnote_layout` 可在页底与紧随正文之间定长切换。
  逐栏模式通过布局调用选择。整页页底脚注可用
  `paginate_blocks_with_page_footnote_reflow` 在后一栏引用与前一栏正文争用空间时
  重试。候选页从第一栏预留实际可用的脚注空间，按原来的正文测量、保持规则和手动
  分页分栏重排。只有脚注引用提前、其他引用未延后且页数未增加时才采用候选。
  调用方可以限制重试次数。
  [二进制节脚注位置](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/681463bb-4e5e-4fbf-92b6-b366c527ea89)
  [二进制分隔符故事](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/8465bee7-6c79-45a9-812e-58b0c5fd6cdc)
- 表格内引用先用 `BinaryTable::cell_at(reference_cp)` 定位源行和单元格，记录引用落在
  该行哪个测量段，再传入 `MeasuredFootnoteAnchor::TableBand`。调用
  `paginate_blocks_with_anchored_footnotes` 可混排正文和行内表格脚注。脚注跟随
  引用所在段，重复表头保留引用记号，脚注正文只排一次。
  [重复表头中的脚注引用](https://www.wps.com/office-quick-solution/document-file-issues/stop-footnote-references-repeating-in-word-table-headers/)

- 尾注用 `read_binary_endnotes` 配对正文引用、编号类型和尾注正文 CP。
  `read_binary_endnote_stories` 提供分隔符、续注分隔符和续注提示。
  `replace_endnote_text` 支持按尾注相对 UTF-16 位置定长写回。
  用 `SectionLayout::note_numbering_settings` 读取脚注和尾注的重启方式、偏移和编号样式。
  旧格式的文档级编号用 `read_binary_legacy_note_numbering`。
  `read_binary_footnote_labels` 从完整的脚注分页结果按物理页或节计数，续注沿用原引用编号。
  `read_binary_endnote_labels` 计算尾注编号和目标节。尾注正文分页和插删待实现。
  [二进制尾注引用](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/50371008-8334-4d3f-80c2-9bcd6dbe1c93)

- `WpsDocument::read_binary_bookmarks` 读取书签名和 UTF-16 起止位置。通过开始记录的
  结束索引配对嵌套或重叠书签。
  [二进制书签示例](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/b5e6b16c-4c09-4eda-81bb-9757385dc9ba)

### 原生二进制 WPS 表格和验证

- 对 `table_structure()` 返回的行调用 `BinaryRow::geometry()` 可读取自动、最小
  或固定行高，表格和单元格的首选宽度，以及行默认留白和逐格覆盖。尺寸使用缇，
  百分比宽度使用五十分之一百分点。这些是直接属性，表格样式仍可独立解析。
- `replace_table_row_operand` 支持定长编辑独占的内联或外部行属性。外部属性写入
  原始 `Data` 流，格式记录的长度和位置保留。共享或重叠的外部记录会返回错误。
  已有直接属性可更新表格首选宽度、单元格首选宽度、行默认边距和逐格边距。
  单元格范围、间距边和记录长度沿用原值。
- 原生样本清单收录 32 个公开发布的 `.wps` 文件，均带有 `WpsCustomData` 流。
  样本覆盖纵向合并、逐格边距、浮动表格、浮动对象、分页和分节。测试核对无修改
  导出逐字节相等，并在一个浮动表格中验证外部行高定长写入和回读。烟台 20 行
  表格还用于多页测量回归，重复表头使用受控标记验证。
  [湖北工业大学样本](https://kjcy.hbut.edu.cn/info/1052/11995.htm) ·
  [烟台市医保局样本](https://ybj.yantai.gov.cn/col/col33364/art/2026/art_77f63f086f48424fae6e54013c29be70.html) ·
  [江苏大学论文模板](https://cs.ujs.edu.cn/info/1428/48707.htm)

```bash
sample_dir="$(mktemp -d)"
while IFS=$'\t' read -r name checksum url origin; do
  curl -fsSL --referer "$origin" "$url" -o "$sample_dir/$name" || exit 1
  printf '%s  %s\n' "$checksum" "$sample_dir/$name" | sha256sum -c - || exit 1
done < tests/native_wps_samples.tsv
WPSIO_NATIVE_SAMPLES="$sample_dir" cargo test --locked --test native_wps -- --ignored
```

### Word 格式兼容回归

测试固定 33 个样本的来源和 SHA-256，包括 LibreOffice、Apache POI、Apache Tika 和学校公开模板。
样本覆盖 VML 与 DrawingML、二进制正文和页眉浮动对象、多节分栏中的浮动表格、
双向文字、手动分页、日文注音，以及 WPS Office 保存的 DOC 和 DOCX。无修改导出校验逐字节相等，
并验证浮动表格定位和二进制注音编辑后可重读。测试不依赖桌面排版应用。
`OoxmlWriter::read_vml_text_paths(part)` 读取同一故事中 VML 形状直接记录的艺术字内容，
保留形状 ID、类型引用和文字样式原值。不计算形状类型继承，不选择兼容回退分支，
不支持绘制、写回或原生 WPS。验证样本是 Word 生成的 `WordArt.docx`。
参见 [Microsoft VML TextPath](https://learn.microsoft.com/en-us/windows/win32/vml/msdn-online-vml-textpath-element)。

```bash
sample_dir="$(mktemp -d)"
python scripts/prepare_writer_samples.py tests/public_layout_samples.tsv "$sample_dir" || exit 1
WPSIO_COMPLEX_SAMPLES="$sample_dir" cargo test --locked --test public_layout -- --ignored
```

着重号可在 `BinaryFormatting` 或 `EffectiveRun` 上调用 `character_emphasis()` 读取。
缺省、显式取消及不识别的值不会互相混淆。二进制使用 [MS-DOC 的 sprmCKcd](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/7022285b-9621-42e9-ad4d-4e02c115ef18)；
真实 `em.docx` 验证 OOXML 五种值，不替代原生样本。这里不决定字形、位置、编辑或绘制。

### 表格与脚注故事

在二进制 Writer 中，`table_structure()` 包含所有故事中的表格。调用
`bind_binary_footnote_tables(&tables)` 可区分正文表格里的脚注引用与实际放在脚注正文里的
表格。返回全表索引和主文档中脚注标记的 CP，不重排表格或脚注。本库实测两个兼容 DOC，
其中正文浮动表格里的脚注正文可定长改写并逐字节撤回；这些不是原生 .wps 或桌面分页验收。

### 读取原生二进制 WPS 的缓存目录

`WpsDocument::read_binary_cached_tocs()` 读取正文里完整的顶层 TOC 域。
它逐层区分代码和缓存结果，保留真实段落、制表符、缓存页码和对应的 UTF-16
原始范围，供导入器按原位置恢复字形及格式；不执行域、不跟随链接、不重算页码。
官方《十四五》147 页样本验证 84 条目录及 UTF-16 原位对应。
目前这一步是 Bridge 的读取能力，不代表 WordCraft 已接上这些目录段落，
也不代表视觉保真；原文件无修改导出仍逐字节一致。

### 原生正文的内嵌公式定位

`BinaryWriter::read_binary_equation_references()` 从正文 EMBED 字段定位旧式公式，
返回分隔符的 UTF-16 位置、对象编号和 `Equation Native` 流长度。只检查字段和
原始存储目录，不执行 OLE、不打开链接、不解码公式。实测江苏大学公开论文模板的
8 处公式，无改动导出保持逐字节一致。旧式非标准字段表、页眉等子文档和公式显示不在此接口范围。
参见 [MS-DOC：ObjectPool Storage](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/f7983581-d107-4a1f-b5f7-f3650e777c04)。

### WPS 保存的公文模板（DOCX）

`OoxmlWriter::read_drawing_shape_outlines(story)` 读取 DrawingML 形状显式保存的线宽、基础
颜色或系统色信息，区分未指定与明确无笔触。组内形状各自保留位置，颜色变换、主题、
VML 和渲染不在此接口内。[学校公开的两份 WPS DOCX 模板](https://yb.czie.edu.cn/2026_09/09_17/content-139076.html)
回归检查版头红线、组内线条和奇偶页脚的选择，不代表支持原生 .wps 或 WPS 专用公文模式。

### 不支持格式的回归

另外固定 3 个 Apache POI 样本，验证错误类型，不计入 33 份可读取的布局样本。
OLE2 包装的加密 OOXML 与加密 DOC 返回 `WpsError::Encrypted`；
早期 Word 6 返回 `WpsError::Unsupported`。这不是解密或早期 WPS 专有格式支持。
识别依据见 [MS-OFFCRYPTO：EncryptedPackage](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-offcrypto/b60c8b35-2db2-4409-8710-59d88a793f83)。

```bash
boundary_dir="$(mktemp -d)"
python scripts/prepare_writer_samples.py tests/format_boundary_samples.tsv "$boundary_dir" || exit 1
WPSIO_FORMAT_BOUNDARY_SAMPLES="$boundary_dir" cargo test --locked --test format_boundary -- --ignored
```

## 分节页眉页脚

- OOXML 用 `read_section_headers(main_part)` 读取各节声明和继承的六个槽。
  `for_page(is_first_in_section, is_even_page_number)` 根据调用方提供的分页信息选择
  实际故事。通过 `insert_section_header` 原子创建部件及引用，通过
  `set_section_header` 绑定现有关系或恢复继承。原共享部件、关系及其媒体保留。
  `set_first_page_headers` 和 `set_even_page_headers` 启用或停用不同页面的故事。
  读取到故事路径后，可调用普通 XML、表格、样式接口处理页眉页脚内容。
  [OOXML 页眉引用](https://learn.microsoft.com/en-us/dotnet/api/documentformat.openxml.wordprocessing.headerreference)
- 二进制用 `document().section_headers()` 读取全局 UTF-16 故事区间及跨节继承，
  区间排除用于分隔故事的保护段落。用 `replace_section_header_text` 按故事
  相对区间修改本节明确定义的文字，要求 UTF-16 长度相等，保留字段控制码、分节和
  格式记录。新增、复制和改长二进制页眉页脚仍需同步重建分节及片段索引。
  [MS-DOC Headers](https://learn.microsoft.com/nl-nl/openspecs/office_file_formats/ms-doc/8465bee7-6c79-45a9-812e-58b0c5fd6cdc)

## WPS Writer 功能清单

| 分类 | 保真范围 | 当前实现 |
|---|---|---|
| 命名样式、主题 | 段落、字符、表格和编号样式。基于、后续、链接、快速样式、默认属性、主题颜色和主题字体。 | OOXML 支持有效段落、字符及表格属性解析，并可解析主题字体和主题颜色。二进制可组合命名样式和直接格式，支持同尺寸替换 STSH。部分特殊级联和实际字形选择待实现。 |
| 字符和多语言版式 | 中西文字体、字号、颜色、高亮、粗斜体、下划线、删除线、上下标、间距、缩放、字距微调、字形效果、语言和双向文字。拼音、竖排、双行合一、合字、带圈字符和着重号。 | OOXML 可编辑现有 XML，二进制提供直接格式记录。支持 OpenType 字形整形、竖排字形和 Unicode 换行。厂商专有版式及跨字体回退待验证。 |
| 段落和编号 | 对齐、缩进、制表位、行距和段前段后、边框底纹、首字下沉、分页控制、大纲级别、项目符号、多级编号、重启和标题绑定。 | OOXML 和二进制支持多级计数、重启、常见编号标签和标记格式。图片编号素材可在 OOXML 查询。复杂本地化格式和行布局待实现。 |
| 表格 | 行列和单元格、宽高及自动调整、网格、合并拆分、嵌套、边框底纹、位置和文字方向、表头重复、跨页和条件样式。 | OOXML 支持直接行列编辑、补齐缺失网格和拆分独立的旧式横向合并。二进制能读取表格结构及标准条件样式，可读取行高、首选宽度和逐格边距，可定长修改已存储的表头、断行和行高。二进制结构性写入和页面布局待实现。 |
| 分节和页面布局 | 纸张方向、页边距、装订线、栏、版心、分节符、页眉页脚、首页及奇偶页、页码、页边框、行号、文档网格和公文版式。 | OOXML 支持分节页眉页脚引用、首页及奇偶页设置和跨节继承。二进制支持读取标准 SEPX 和故事区间，以及定长属性或故事文本编辑。支持按已测量行高规划页面与分栏；全页自动重排和真实 WPS 视觉比对待验证。 |
| 图形和对象 | 图片、裁剪、定位、文字环绕、水印、形状、文本框、艺术字、公式、图表、嵌入对象及其关系。 | OOXML 可定点更新现有部件并保留其他对象与关系。二进制保真写入保留这些记录。支持原生浮动锚点、组合坐标、分页表格环绕、页内碰撞和正文图形锚点迭代重排。 |
| 引用、审阅和控件 | 目录、题注、交叉引用、域及缓存结果、超链接、书签、脚注尾注、批注、修订、内容控件。 | OOXML 保留原部件及现有引用。二进制保留原记录。结构性编辑后的引用重算、修订匹配和页面级验证仍待完成。 |

功能清单参考 WPS 的样式、表格、中文版式和公文资料，以及文件格式规定。具体
发行版本的专有结构需要真实保存样本补齐。 [WPS 关于样式](https://www.wps.cn/learning/question/detail/id/334731.html) · [WPS 表格](https://plus.wps.cn/blog/p115281.html) · [WPS 中文版式](https://www.wps.cn/learning/course/detail/id/14400) · [WPS 分页和分节](https://www.wps.cn/learning/question/detail/id/334744) · [WPS 公文版式](https://www.wps.cn/learning/question/detail/id/333544) · [ECMA-376](https://ecma-international.org/publications-and-standards/standards/ecma-376/) · [MS-DOC](https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-doc/ccd7b486-7881-484c-a137-51170af7cc22)

每项的保真验收包括原样往返、目标属性修改、验证其余部件或记录、应用回读，
以及适用时在同字号、字体、纸张和应用版本下逐页对比。当前 OOXML 编辑器支持
经典 ZIP。共享对象或带出边部件的批量迁移、ZIP64 编辑仍待实现。
签名包可原样导出，已签名内容的编辑会返回错误。

## 原生 .wps 剩余工作清单

按版面依赖推进。每项记录原生文件的读取、布局、编辑写回和 WPS 回读验证进度。

1. **组合图形与对象**。已接入嵌套坐标、翻转、旋转和子图形环绕轮廓。待补组内文本框、
   组合属性写回及视觉校验。
2. **整页环绕和锚点重排**。正文浮动图形与跨页浮动表格已支持随宿主换页、页内避让
   和收敛检测。页眉页脚对象可逐页选取定位。待补 WPS 桌面逐页对照。
3. **脚注及栏尾版式**。逐栏脚注、跨栏续注、紧随正文脚注及整页页底脚注回排已接入。
   异宽正文支持段落之间和段内跨栏重断行。同页连续分节可混排脚注和行内表格，脚注区
   可参与浮动对象避让。逐栏脚注支持同页栏宽变化。待补混合节尾自动平衡和异宽续注重测。
4. **复杂文字和段落版式**。文档网格已提供读写和行高对齐；首字下沉可读取位置、行数和间距，
   并根据实测字形及行高定位。已支持直接首字下沉格式定长写回。待补完整竖排页面、
   带圈字符、公文网格渲染、厂商编号、图片项目符号和标题跨页的保真验收。
5. **表格与页眉页脚的结构写入**。原生插删行列、合并拆分、嵌套和自动列宽；
   新建、复制或改变页眉页脚长度时同步维护故事、字段、分节和片段索引。
6. **复杂对象与文档引用**。覆盖艺术字、公式、图表、嵌入对象的原生编辑，
   以及结构改动后的目录、域、书签、夹注和修订引用重算。已读取二进制书签和注释编号设置；
   已接入基于实测页的脚注编号和尾注目标节。尾注正文分页及插删后引用重算待实现。
7. **专有格式和验收**。补齐不同 WPS 版本真实文件，对照 WPS 桌面的打开、改样式、
   另存和逐页版面。早期专有容器需要单独确认和实现。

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
