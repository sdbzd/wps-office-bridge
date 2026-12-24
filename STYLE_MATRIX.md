# 文件样式与版式清单

更新基线：已发布的 [WordCraft + WPSIO Test.9](https://github.com/sdbzd/wps-office-bridge/releases/tag/wordcraft-wpsio-test.9)（2026-12-23）。
本清单首先面向常用文字文档，不以特殊或加密格式作为当前兼容目标。
下方 66 项表格记录 **Bridge 库工程范围**（不是 WPS 所有菜单，也不是通过率），
默认指 OLE2 二进制 `.wps/.wpt`；OOXML 项与 WordCraft 集成版的验证单独说明。
原样拷贝不等于实现未知格式，属性往返不等于全部版式或视觉一致。

- **读取 / 写回 / 布局**：`有`（满足该条定义）、`部分`（仅备注范围）、
  `缺`（明确没有）、`待核`（尚无足够证据）、`不适用`。
- **WPS 桌面**：`待验` 不等于功能没实现；`已验` 需要版本、样本、操作和结果。
  [早期 WPS 12.0 记录](FORMAT_NOTES.md) 含部分文字改写回读，不等于本清单逐项桌面验收。
- **回归证据**：`CI` 是默认 GitHub Actions 执行的测试；`样本` 标记需显式
  提供外部文件后运行的测试。它们只保护测试断言的行为，不覆盖整行功能。
  `—` 表示未挂独立回归。真实样本仅测试读取/写回时，不能代替 WPS 桌面版面对照。

## 当前集成版已验证的变化

以下针对 WordCraft Windows x64 集成版的原生 DOC/WPS 导入、另存为 DOCX 和独立重开。
与下方 Bridge 库直接编辑和原生写回能力分开，不改变相关「写」列的含义。

- CHR-03 / CHR-04 / CHR-06：保留合法高亮值和显式清除、上下标和基线偏移、字符宽度百分比与字偶距阈值；已验证相关原生文件属性首存和重开。
- CHR-07：已验证 en-US 与 zh-CN 两个独立语言轴。其他区域语言及复杂双向文字不在本次验证结论内。
- PAR-03 / PAR-05 / PAR-08：段落字体对齐（基线、居中实测；显式值及缺失/无效值分开）、行单位间距及 WordWrap 明确开关保留。字体对齐是文件属性结论，不是实际字形位置证明。
- PAR-04 / PAR-11：继承 Test.5 的默认制表位、无列表误编号修复；跨节快速滚动编辑曾在 Test.5 实机验证，Test.9 保留源码且没有重复回放该 GUI 场景。
- Test.9 Windows engine/docbin/docx 通过 2,163 项，2 项原有忽略；原生 CLI smoke 及新增属性首存、独立重开通过。

WordCraft 0.22 集成、原生简体中文界面资源与新增中英混排 DOCX 往返测试均在构建验证中，尚未发布，不计入上述已验证范围。复杂网格、公文专项排版及原生 WPS 直接写回仍按下表边界处理。

## 改动如何防回退

1. 改样式前，PR 写清受影响的编号和预期变化；先确认已有断言，再加用例覆盖本次变化。
2. 行为变更不能靠删掉、跳过或放宽原断言通过。若 WPS 证明旧行为错，提交最小真实样本、
   WPS 版本、复测结果及替换断言。不要重复使用已分配的编号。
3. 保真用例区分原样逐字节相同、改后只动目标及必要关联、WPS 打开与页面对照。
   有关联的交叉场景也要测，例如脚注与跨页表格、连续分节与异宽分栏。
4. 默认 CI 检查编号、证据引用和测试是否被加上忽略标记。标为 `样本` 的套件仍需按
   [接入文档](INTEGRATION.md) 准备文件，或运行 [独立的真实样本工作流](.github/workflows/writer-samples.yml)；未来获得合法可分发的固定样本后，
   应将关键样本放进 CI，而不是将“仅手动”标作默认保护。


## 字符、字体与中文文字

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| CHR-01 | 中西文字体、字体表和字体槽 | 部分 | 缺 | 部分 | 待验 | 读取字体表；整形依赖调用方提供字库，未证明 WPS 缺字回退一致 | CI `tests/text_layout.rs::fallback_fonts_share_emu_scale_and_preserve_graphemes_and_visual_order` |
| CHR-02 | 字号、粗体、斜体 | 部分 | 缺 | 部分 | 待验 | 可解析常用字符修饰；不承诺通用属性写回或 WPS 度量一致 | CI `tests/writer.rs::binary_lookups_apply_style_modifiers_then_resolve_relative_character_toggles` |
| CHR-03 | 颜色、高亮、字符底纹、下划线、删除线 | 部分 | 缺 | 待核 | 待验 | 已验字符高亮、字体颜色和字符底纹，区分自动、明确 RGB 和无记录；已实测下划线单线、清除、自动色及缺省；复杂下划线仅构造测试；原生 WPS 单线删除线关闭、兼容 DOC 双线启用及继承求值有回归；写回和视觉待验 | CI `tests/binary_highlight.rs::highlight_uses_character_layers_and_does_not_confuse_color_or_shading`; 样本 `tests/native_wps.rs::native_character_highlight_distinguishes_yellow_clear_and_absence`; CI `tests/binary_character_color.rs::character_color_keeps_auto_as_an_override`; 样本 `tests/native_wps.rs::native_character_color_preserves_automatic_reset_and_full_rgb`; CI `tests/binary_character_shading.rs::character_shading_resolves_layers_without_leaking_other_color_properties`; 样本 `tests/native_wps.rs::native_character_shading_distinguishes_white_automatic_and_absence`; CI `tests/binary_character_underline.rs::underline_shape_and_color_resolve_independently`; 样本 `tests/native_wps.rs::native_character_underline_keeps_single_clear_and_automatic_color`; CI `tests/binary_character_strike.rs::strike_keeps_independent_settings_and_explicit_reset`; 样本 `tests/native_wps.rs::native_single_strike_explicitly_off`; 样本 `tests/public_layout.rs::public_legacy_doc_decodes_double_strike` |
| CHR-04 | 上标、下标和字符基线 | 部分 | 缺 | 待核 | 待验 | 已验上标、下标、恢复普通及有符号半点基线偏移；未验证实际字体位置或渲染 | CI `tests/binary_character_position.rs::script_resets_and_baseline_overrides_remain_independent`; 样本 `tests/native_wps.rs::native_character_script_and_baseline_keep_resets_and_signed_offsets` |
| CHR-05 | 全大写、小型大写、隐藏文字 | 部分 | 缺 | 待核 | 待验 | 原生 WPS 实测全大写显式关闭；真实二进制 DOC 实测三项启用；原生启用与视觉规则待验 | CI `tests/binary_character_visibility.rs::relative_visibility_operands_are_not_absolute_true`; 样本 `tests/native_wps.rs::native_all_caps_false_is_not_the_east_asian_hint`; 样本 `tests/public_layout.rs::public_legacy_doc_has_small_caps_all_caps_and_hidden_text` |
| CHR-06 | 字符间距、缩放、字距微调 | 部分 | 缺 | 部分 | 待验 | 已验正负字距、水平缩放和字偶距阈值；未将全部规则接入 WPS 对照排版 | CI `tests/binary_character_spacing.rs::character_spacing_keeps_three_independent_units`; 样本 `tests/native_wps.rs::native_character_spacing_preserves_tracking_scale_and_kerning` |
| CHR-07 | 双向文字、混排及语言设置 | 部分 | 缺 | 部分 | 待验 | 整形测试覆盖部分字形与视觉顺序；复杂页面待核 | CI `tests/text_layout.rs::fallback_fonts_share_emu_scale_and_preserve_graphemes_and_visual_order` |
| CHR-08 | 拼音、注音 | 部分 | 部分 | 部分 | 待验 | 支持已知二进制结构的读和局部编辑；注音度量与源位置有回归 | CI `tests/text_layout.rs::ruby_and_warichu_measure_atomic_advance_and_source_positions`; 样本 `tests/public_layout.rs::public_writer_layout` |
| CHR-09 | 双行合一和括号 | 部分 | 缺 | 部分 | 待验 | 可读已知中文排版属性，可测量；组合渲染未验收 | CI `tests/writer.rs::binary_east_asian_properties_expose_document_rules_and_double_line_style`; CI `tests/text_layout.rs::ruby_and_warichu_measure_atomic_advance_and_source_positions` |
| CHR-10 | 竖排字形与整页竖排 | 部分 | 缺 | 部分 | 待验 | 保留分节流向、横排规划器拒绝竖排或未知流向；真实横排显式值、缺省及构造竖排已核，完整竖排页面未做 | CI `tests/writer.rs::binary_section_direction_is_preserved_and_not_paginated_as_horizontal`; 样本 `tests/public_layout.rs::public_legacy_page_explicitly_stores_horizontal_flow`; 样本 `tests/native_wps.rs::native_page_direction_can_be_unspecified` |
| CHR-11 | 带圈字符、合字、着重号 | 部分 | 缺 | 待核 | 待验 | 仅着重号：二进制构造验证存储值和显式清除，真实 DOCX 验证五种值；原生启用样本、带圈字符、合字和绘制未验 | CI `tests/character_emphasis.rs::binary_emphasis_keeps_absence_clear_and_unknown_distinct`; CI `tests/ooxml.rs::ooxml_emphasis_uses_inherited_marks_and_keeps_explicit_clear`; 样本 `tests/public_layout.rs::public_docx_resolves_all_five_emphasis_values` |
| CHR-12 | 禁则、标点挤压和溢出 | 部分 | 缺 | 部分 | 待验 | 已有禁则与测量换行；黄石原件分别读取行尾悬挂显式开、行首紧排显式关和未存储。另可读文档级标点压缩、字距调整和网格兼容位；尚未实现悬挂、压缩绘制或 WPS 视觉验收 | CI `tests/text_layout.rs::chinese_constraints_apply_to_the_fitted_line_and_keep_hard_breaks`; 样本 `tests/native_paragraph_typography.rs::native_huangshi_document_compression_is_not_punctuation_kerning`; CI `tests/native_paragraph_typography.rs::paragraph_typography_preserves_each_setting_and_validates_bool8`; 样本 `tests/native_paragraph_typography.rs::native_huangshi_stores_line_end_and_line_start_preferences_independently` |

## 段落、命名样式与编号

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| PAR-01 | 命名段落/字符样式、基样式和直接格式 | 部分 | 部分 | 部分 | 待验 | 支持继承链和部分级联；样式表只能同尺寸替换 | CI `tests/writer.rs::style_chain_preserves_base_order_and_rejects_cycles`; CI `tests/writer.rs::binary_style_and_section_edits_keep_their_physical_records` |
| PAR-02 | 命名样式后续、链接、快速样式与默认值 | 部分 | 缺 | 待核 | 待验 | 实测计数样式表的后续样式、双向链接与快捷标记；默认值和早期专有样式扩展仍待核 | CI `tests/binary_named_style.rs::standard_metadata_keeps_zero_next_and_optional_link_distinct`; 样本 `tests/native_wps.rs::native_named_styles_keep_next_link_and_quick_flags` |
| PAR-03 | 对齐、首行/悬挂缩进和段前段后 | 部分 | 缺 | 部分 | 待验 | 已验真实悬挂缩进和分散对齐；黄石页脚保留同时存在的字数及 twip 缩进；保留行单位段距符号及逻辑/物理对齐区别；页脚排版仍未对齐 | CI `tests/paragraph_operands.rs::character_indents_and_line_based_spacing_use_signed_two_byte_operands`; 样本 `tests/native_wps.rs::native_character_hanging_indents_remain_negative`; CI `tests/binary_paragraph_alignment.rs::paragraph_alignment_keeps_physical_and_logical_values_distinct`; 样本 `tests/native_wps.rs::native_distributed_alignment_overrides_legacy_compression`; 样本 `tests/header_floats.rs::native_huangshi_publisher_keeps_both_indent_units_and_literal_spaces` |
| PAR-04 | 制表位、前导符 | 部分 | 缺 | 待核 | 待验 | 解析逐层增删、有符号位置、对齐与前导符；未对照 WPS 绘制 | CI `tests/binary_tabs.rs::tab_layers_apply_signed_positions_tolerance_and_leaders`; 样本 `tests/native_wps.rs::native_custom_tab_stops_preserve_paragraph_and_footer_alignment` |
| PAR-05 | 固定/最小/倍数行距 | 有 | 部分 | 部分 | 待验 | 读取有效的固定值、最小值和精确倍率；原位改写正文中独立且已有的直接行距，不新增属性或改继承样式；不代表字体度量或实机分页一致 | CI `tests/binary_line_spacing.rs::line_spacing_resolves_latest_stored_rule_without_inventing_defaults`; 样本 `tests/native_wps.rs::native_line_spacing_preserves_exact_minimum_and_fractional_rules`; 样本 `tests/native_large_wps.rs::official_indicator_table_resolves_single_spacing_over_fixed_style`; CI `tests/writer.rs::binary_line_spacing_writer_validates_scope_and_keeps_the_exact_flag`; 样本 `tests/native_wps.rs::native_direct_line_spacing_edit_preserves_other_binary_content` |
| PAR-06 | 段落边框、底纹和叠加规则 | 部分 | 缺 | 待核 | 待验 | 已验底纹和边框属性，保留无边线的存储边距；未验可见线、跨段叠加和绘制 | CI `tests/binary_paragraph_shading.rs::legacy_and_modern_shading_are_distinct_in_the_property_cascade`; 样本 `tests/native_wps.rs::native_paragraph_shading_keeps_automatic_white_and_absence_distinct`; CI `tests/binary_paragraph_borders.rs::paragraph_border_overrides_preserve_side_and_value`; 样本 `tests/native_wps.rs::native_paragraph_borders_keep_stored_spacing_even_without_a_line` |
| PAR-07 | 首字下沉与悬挂 | 部分 | 部分 | 部分 | 待验 | 改已有直接属性，不能新增；真实样本入口不等于已取得样本 | CI `tests/writer.rs::binary_drop_cap_changes_only_existing_inline_or_external_operands`; 样本 `tests/native_drop_cap.rs::native_drop_cap_edit_is_reversible` |
| PAR-08 | 孤行控制、段中不分页、与下段同页 | 部分 | 缺 | 部分 | 待验 | 二进制 Bool8 保留有效开关，不让无效操作数改写继承值；实机分页仍待对照 | CI `tests/native_widow_precedence.rs::malformed_widow_does_not_override_an_explicit_setting_or_the_default`; 样本 `tests/native_widow_precedence.rs::native_widow_flags_match_composed_body_marks`; CI `tests/writer.rs::source_column_tail_reshapes_from_the_split_cp_and_obeys_widow_control`; CI `tests/writer.rs::continuous_column_balancing_preserves_keep_chains_and_manual_breaks` |
| PAR-09 | 手工换行、分页与分栏符 | 部分 | 缺 | 部分 | 待验 | 有 UTF-16 断点读与布局；不支持任意插入或移除 | CI `tests/writer.rs::reads_binary_manual_break_positions_as_utf16` |
| PAR-10 | 大纲、标题绑定与多级编号 | 部分 | 缺 | 部分 | 待验 | 常见级别选择、覆盖和起始值可读；标题跨页显示待核 | CI `tests/writer.rs::binary_list_levels_resolve_piece_selectors_and_instance_overrides` |
| PAR-11 | 编号续编、重启、项目符号与本地化 | 部分 | 缺 | 部分 | 待验 | 常见编号可求值；WPS 专有编号与图片项目符号仍待核 | CI `tests/writer.rs::binary_list_levels_resolve_piece_selectors_and_instance_overrides` |

## 页面、分节与页眉页脚

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| PAG-01 | 纸型、方向、版心和页边距 | 部分 | 部分 | 部分 | 待验 | 标准 SEPX 属性可读，已有定长操作数可改；效果未桌面对照 | CI `tests/writer.rs::binary_style_and_section_edits_keep_their_physical_records` |
| PAG-02 | 镜像页边距、装订线与书籍布局 | 部分 | 部分 | 部分 | 待验 | 读取已有装订模式，可定点编辑支持的值；组合几何待核 | CI `tests/writer.rs::binary_page_geometry_uses_dop_gutter_and_sepx_page_number_style`; 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip` |
| PAG-03 | 页码格式、节起始页码与重启 | 部分 | 部分 | 部分 | 待验 | 读取节页码格式；按保存的横线和空格计算标签；黄石页码在外侧页脚文本框，并能定位缓存字段结果的 UTF-16 区间（源为 14 pt）；不等于正式渲染 | CI `tests/writer.rs::binary_page_geometry_uses_dop_gutter_and_sepx_page_number_style`; CI `tests/writer.rs::binary_page_number_in_dash_keeps_both_delimiters_and_spaces`; 样本 `tests/native_wps.rs::native_number_in_dash_matches_wps_cached_page_labels`; 样本 `tests/header_floats.rs::native_huangshi_page_field_in_an_outside_footer_shape` |
| PAG-04 | 分节、同页连续分节和奇偶页 | 部分 | 缺 | 部分 | 待验 | 可解析及规划部分组合；新增分节和全量视觉不在已证范围 | CI `tests/writer.rs::continuous_column_changes_share_page_notes_and_move_rows_that_cannot_fit` |
| PAG-05 | 等宽/异宽分栏、跨栏断行 | 部分 | 缺 | 部分 | 待验 | 异宽可重断行；混合节尾自动平衡和组合待核 | CI `tests/writer.rs::unequal_column_tail_uses_each_widths_line_measurements_and_keep_rules`; CI `tests/writer.rs::source_column_tail_reshapes_from_the_split_cp_and_obeys_widow_control` |
| PAG-06 | 栏尾平衡及手动栏尾 | 部分 | 部分 | 部分 | 待验 | 有平衡选项及部分节尾布局；混合场景不算全做完 | CI `tests/writer.rs::continuous_column_balancing_respects_widows_and_uses_only_the_section_tail` |
| PAG-07 | 文档网格、字符与行节距 | 部分 | 部分 | 部分 | 待验 | 已有行距可改并回读；已测行高可按表格兼容位选择是否吸附；可读段落吸附覆盖。黄石原件有 312 twip 行网格且正文无覆盖。WPS 视觉仍待验 | 样本 `tests/native_document_grid.rs::native_grid_pitch_is_updated_in_place`; 样本 `tests/native_document_grid.rs::native_grid_honors_the_table_line_height_compatibility_bit`; CI `tests/native_document_grid.rs::binary_paragraph_grid_override_preserves_absence_and_rejects_invalid_bool8`; 样本 `tests/native_document_grid.rs::native_huangshi_line_grid_is_not_an_explicit_paragraph_opt_out` |
| PAG-08 | 公文版头、红线、版记及专用公文样式 | 待核 | 缺 | 待核 | 待验 | 仅 OOXML：两份 WPS 公文模板验证红线笔触、组内线条和页脚分流；原生 WPS、专用模式与桌面版面对照未验 | CI `tests/ooxml.rs::drawing_shape_strokes_keep_explicit_no_fill_and_zero_width`; 样本 `tests/public_layout.rs::public_wps_templates_keep_red_rule_group_strokes_and_footer_selection` |
| PAG-09 | 页边框、行号和稿纸网格 | 部分 | 缺 | 待核 | 待验 | 已验页边框四边、明确设置为无边框及偏移参考；有线外观仅构造测试，行号、稿纸与视觉待验 | CI `tests/binary_page_borders.rs::page_borders_keep_edge_and_placement_overrides_independent`; 样本 `tests/native_wps.rs::native_page_border_separates_no_line_and_page_edge_placement` |
| PAG-10 | 首页/奇偶页页眉页脚与继承 | 部分 | 部分 | 部分 | 待验 | 故事选取与等长文字编辑；新增、复制、改长未完成 | CI `tests/writer.rs::binary_section_headers_use_global_story_ranges_and_preserve_guards` |
| PAG-11 | 页眉页脚里的浮动对象 | 部分 | 缺 | 部分 | 待验 | 按页选择故事/锚点；桌面逐页位置待核 | 样本 `tests/header_floats.rs::native_footer_shape_is_reused_on_each_page_with_its_measured_host` |

## 表格

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| TBL-01 | 行列网格、嵌套、合并结构读取 | 部分 | 缺 | 部分 | 待验 | 能解析行列和合并关系；真实长表覆盖两套列界和内嵌纵向合并；另有外置段落属性的真实 22 行表；不保证消费端保留布局，未实现原生结构写回 | 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip`; 样本 `tests/native_wps.rs::native_wuhan_long_table_preserves_mixed_grid_and_vertical_merge`; 样本 `tests/native_large_wps.rs::official_indicator_table_preserves_external_rows_and_cell_padding` |
| TBL-02 | 首选表宽/单元格宽、单位与自动列宽 | 部分 | 部分 | 部分 | 待验 | 已有宽度可作定长修改；可区分直接自动调宽、显式关闭、缺省和保留值，尚不决策整表布局、不写此标志 | CI `tests/writer.rs::binary_table_row_exposes_direct_geometry_and_repeat_header`; CI `tests/binary_table_autofit.rs::direct_settings_are_distinct_and_last_operand_wins`; 样本 `tests/binary_table_autofit.rs::genuine_native_rows_distinguish_explicit_auto_fit_from_width`; 样本 `tests/native_table_geometry_edits.rs::native_direct_table_geometry_edits_touch_only_target_bytes` |
| TBL-03 | 单元格内边距和逐格覆盖 | 部分 | 部分 | 部分 | 待验 | 真实样本验证已有直接值修改，并区分逐格清零、单侧覆盖与默认边距；不代表可任意创建操作数 | 样本 `tests/native_table_geometry_edits.rs::native_direct_table_geometry_edits_touch_only_target_bytes`; 样本 `tests/native_large_wps.rs::official_indicator_table_preserves_external_rows_and_cell_padding` |
| TBL-04 | 行高、跨页断行和重复表头 | 部分 | 部分 | 部分 | 待验 | 已有行属性可定长修改；重复带脚注表头有布局回归 | CI `tests/writer.rs::binary_table_row_exposes_direct_geometry_and_repeat_header`; CI `tests/writer.rs::binary_tables_repeat_leading_headers_between_columns_and_pages`; 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip` |
| TBL-05 | 条件表格样式、条带、角单元格 | 部分 | 缺 | 部分 | 待验 | 标准 MS-DOC 条件级联可解析；WPS 专有样式表仍有缺口 | CI `tests/writer.rs::binary_table_styles_apply_base_band_corner_and_direct_row_layers` |
| TBL-06 | 单元格边框、底纹、对齐和文字方向 | 部分 | 部分 | 待核 | 待验 | 已有垂直对齐可局部读写；可读现代直接边框和取消边框，未核冲突叠加、跨页绘制、底纹和方向 | 样本 `tests/native_table_geometry_edits.rs::native_cell_vertical_alignment_is_read_and_reversible`; 样本 `tests/native_table_geometry_edits.rs::native_cell_range_alignment_overrides_only_selected_cells`; 样本 `tests/native_table_geometry_edits.rs::native_modern_table_borders_distinguish_color_and_explicit_no_border` |
| TBL-07 | 浮动表格位置、跨页重锚和环绕 | 部分 | 缺 | 部分 | 待验 | 按测量可重排；可读原生相邻行的直接位置证据，不自动拆表、不修改环绕或写回 | CI `tests/writer.rs::floating_table_reflow_reanchors_continuations_and_respects_fixed_objects`; 样本 `tests/binary_table_placement.rs::native_wuhan_publisher_float_is_visible_without_changing_table_addresses`; 样本 `tests/binary_table_placement.rs::compatible_floating_tables_keep_their_source_rows` |

## 图形、图片与对象

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| OBJ-01 | 图片、裁剪、缩放和透明度 | 部分 | 缺 | 部分 | 待验 | 图片资源可读取部分内容；裁剪等绘制效果需单独取样 | 样本 `tests/public_layout.rs::public_writer_layout` |
| OBJ-02 | 浮动图形、锚点、位置与碰撞 | 部分 | 缺 | 部分 | 待验 | 有迭代重锚和收敛检测；最终 WPS 页面坐标未验 | CI `tests/writer.rs::iterative_float_reflow_moves_anchors_with_the_body_and_stops_on_a_cycle`; CI `tests/text_layout.rs::binary_float_collisions_relocate_contours_and_remeasure_wrapped_text` |
| OBJ-03 | 四周/紧密/穿越/上下环绕 | 部分 | 缺 | 部分 | 待验 | 已知模式和轮廓可规划；复杂组合桌面对照待补 | CI `tests/text_layout.rs::binary_float_collisions_relocate_contours_and_remeasure_wrapped_text`; 样本 `tests/public_layout.rs::public_writer_layout` |
| OBJ-04 | 组合图形：嵌套、旋转、翻转 | 部分 | 缺 | 部分 | 待验 | 坐标变换和已知轮廓可读/布局；组合属性写回未完成 | 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip` |
| OBJ-05 | 文本框、组合内文本框和水印 | 部分 | 缺 | 部分 | 待验 | 实测原生正文及页眉文本框的形状编号和文字区间；组合编辑、水印语义及视觉仍待核 | CI `tests/writer.rs::document_without_textbox_stories_has_no_textboxes`; 样本 `tests/native_wps.rs::native_textboxes_keep_main_and_header_shape_ids_and_cp_ranges`; 样本 `tests/public_layout.rs::public_legacy_header_textbox_retains_shape_id_and_body` |
| OBJ-06 | 艺术字、公式、图表 | 部分 | 缺 | 待核 | 待验 | 原生正文内嵌的旧式公式已验定位；不解析公式、不启动嵌入组件，原生艺术字和图表未验；OOXML VML 艺术字见 XML-05 | 样本 `tests/native_wps.rs::native_ujs_locates_eight_embedded_equations_without_opening_them`; 样本 `tests/public_layout.rs::ordinary_object_pool_entries_are_not_equations` |
| OBJ-07 | 嵌入对象和原生对象关系 | 部分 | 缺 | 不适用 | 待验 | 可保留嵌套流；不可据此承诺修改对象内容 | CI `tests/writer.rs::nested_stream_edits_are_exact_and_failures_leave_the_image_unchanged` |

## 脚注、引用与审阅

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| REF-01 | 脚注引用、正文、编号和重启 | 部分 | 部分 | 部分 | 待验 | 局部等长编辑与部分编号；不是插删脚注 | CI `tests/writer.rs::binary_footnotes_keep_reference_and_text_ranges_after_preserving_edit`; 样本 `tests/native_note_numbering.rs::native_note_settings_follow_document_versions` |
| REF-02 | 脚注位置、整页/逐栏及紧随正文 | 部分 | 部分 | 部分 | 待验 | 已有节位置可改，整页和逐栏有测量回归 | CI `tests/writer.rs::binary_section_footnote_placement_round_trips_as_one_byte`; CI `tests/writer.rs::page_footnote_reflow_reserves_space_before_the_first_column` |
| REF-03 | 跨页续注、分隔符、续注提示 | 部分 | 缺 | 部分 | 待验 | 可规划已知续注区，异宽续注重新度量仍待 | CI `tests/writer.rs::column_bottom_footnote_continues_in_reading_order_across_columns_and_pages`; CI `tests/writer.rs::continuation_notices_budget_each_page_and_do_not_appear_after_the_last_band` |
| REF-04 | 表格内脚注与重复表头 | 部分 | 缺 | 部分 | 待验 | 引用随源单元格布局，重复表头不重复正文；真实兼容 DOC 区分正文表格中的引用与脚注正文内的表格 | CI `tests/writer.rs::table_footnotes_follow_their_bands_and_repeat_headers_only_as_rows`; 样本 `tests/public_layout.rs::public_binary_footnote_tables_bind_only_to_their_containing_story` |
| REF-05 | 尾注编号、目标节和正文 | 部分 | 部分 | 缺 | 待验 | 已有文字可等长写回；尾注正文分页、结构插删未完成 | CI `tests/writer.rs::binary_endnote_edit_preserves_other_stories_and_reference_tables`; 样本 `tests/native_note_numbering.rs::native_note_settings_follow_document_versions` |
| REF-06 | 书签、章节与文本位置引用 | 部分 | 缺 | 不适用 | 待验 | 书签 UTF-16 范围可读；结构变更后的引用重算未实现 | 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip` |
| REF-07 | 目录、题注、交叉引用、域和超链接 | 部分 | 缺 | 待核 | 待验 | 层级区分目录及嵌套域代码、缓存结果；原生 84 条保留段落、制表符、原始 CP 和缓存页码。未将其用于 WordCraft 布局，不执行域或重算目录 | CI `tests/writer.rs::binary_field_positions_follow_utf16_before_and_inside_nested_fields`; 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip`; 样本 `tests/native_large_wps.rs::official_147_page_wps_is_read_and_exported_byte_for_byte` |
| REF-08 | 批注、修订、保护与内容控件 | 部分 | 缺 | 待核 | 待验 | 已实测兼容 DOC 的批注标记和正文范围、原生无批注样本；未验证原生批注编辑、修订、保护或内容控件 | CI `tests/writer.rs::document_without_comments_returns_an_empty_list`; 样本 `tests/public_layout.rs::public_legacy_doc_has_comment_reference_and_body`; 样本 `tests/native_wps.rs::native_wps_without_comments_has_no_phantom_markers` |

## 格式边界

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| FMT-01 | 普通二进制 .wps/.wpt：原样保存 | 有 | 不适用 | 不适用 | 待验 | 常规 33 份原生 .wps 逐字节一致；另有可选 147 页政府样本验证旧版尾标记的读取与原样导出，不支持原地编辑 | CI `tests/writer.rs::binary_writer_preserves_formatting_and_extensions_in_both_cfb_versions`; 样本 `tests/native_wps.rs::public_native_wps_layout_and_round_trip` |
| FMT-02 | .wpsx/.docx 路由与独立 OOXML 路径 | 有 | 部分 | 部分 | 待验 | 按容器识别；OOXML 的读写/布局不计入原生 .wps 支持率 | CI `tests/writer.rs::ooxml_template_routes_by_manifest_and_keeps_original_package`; CI `tests/ooxml.rs::local_edits_cover_named_style_table_and_section` |
| FMT-03 | 早期专有容器或加密文件 | 缺 | 缺 | 不适用 | 待验 | 只验清楚拒绝：OLE2 包装的加密 OOXML 与加密 DOC 返回加密错误，Word 6 返回不支持；未验证早期 WPS 专有容器，不解密 | CI `tests/format_boundary.rs::encrypted_package_requires_both_root_streams`; 样本 `tests/format_boundary.rs::public_format_boundaries_are_refused` |
| FMT-04 | 未知流与不支持的变长编辑 | 部分 | 缺 | 不适用 | 待验 | 已知定长编辑保留其他内容；拒绝未支持操作；真实 .wps 正文与外置表格属性编辑可换序并逐项撤回 | 样本 `tests/native_table_geometry_edits.rs::native_text_and_external_table_edits_compose_and_revert_byte_exactly`; CI `tests/writer.rs::binary_writer_preserves_formatting_and_extensions_in_both_cfb_versions`; CI `tests/writer.rs::nested_stream_edits_are_exact_and_failures_leave_the_image_unchanged` |

## OOXML 路径专项（.wpsx/.docx）

| 编号 | 能力 | 读 | 写 | 排 | WPS 桌面 | 当前边界 | 回归证据 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| XML-01 | 命名样式、主题字体/颜色、条件样式级联 | 部分 | 部分 | 部分 | 待验 | 读取有效属性并支持定点 XML 编辑；仅 OOXML，不能外推到二进制 | CI `tests/ooxml.rs::cascade_applies_table_conditions_numbering_named_styles_and_direct_properties`; CI `tests/ooxml.rs::theme_font_families_use_settings_languages_and_later_literal_overrides`; CI `tests/ooxml.rs::theme_colors_resolve_composed_text_borders_and_shading` |
| XML-02 | 表格行列增删、合并、拆分和嵌套 | 部分 | 部分 | 部分 | 待验 | 可编辑支持范围内的直接表格结构；混合旧式横纵合并需独立处理 | CI `tests/ooxml.rs::table_grid_resolves_nested_and_merged_cells_and_row_splices_are_atomic`; CI `tests/ooxml.rs::rectangular_merge_preserves_text_order_and_outside_cells`; CI `tests/ooxml.rs::splitting_a_rectangular_merge_retains_content_in_the_origin`; CI `tests/ooxml.rs::edits_implicit_grid_and_legacy_horizontal_merge_without_losing_surviving_cells` |
| XML-03 | 编号标记、样式关联和续编 | 部分 | 部分 | 部分 | 待验 | 可求值常见编号；定点改已有 XML，不代表完整编号编辑器 | CI `tests/ooxml.rs::numbering_labels_track_linked_instances_and_section_restarts`; CI `tests/ooxml.rs::numbering_style_links_choose_bound_levels_and_respect_outer_overrides` |
| XML-04 | 页眉页脚、关系、内容类型与部件 | 部分 | 部分 | 不适用 | 待验 | 支持已知创建/重绑/继承范围，保留共享部件 | CI `tests/ooxml.rs::section_header_footers_follow_page_variants_and_preserve_shared_parts`; CI `tests/ooxml.rs::related_part_edits_update_relationships_and_manifest_without_reserializing_other_xml` |
| XML-05 | 浮动对象、曲线环绕及 VML/DrawingML | 部分 | 部分 | 部分 | 待验 | 读取已知锚点和轮廓；真实 DOCX 验证读取 VML 艺术字文本及直接样式，不处理形状类型继承或艺术字绘制 | CI `tests/ooxml.rs::legacy_vml_and_alternate_drawings_wrap_once`; CI `tests/ooxml.rs::parses_ruby_anchors_and_contour_wrap_without_changing_package`; CI `tests/ooxml.rs::vml_text_paths_keep_direct_values_and_skip_templates_and_spoofs`; 样本 `tests/public_layout.rs::public_wordart_reads_shape_text_without_rendering` |
| XML-06 | 签名、未知部件及重新打包 | 部分 | 部分 | 不适用 | 待验 | 原样导出可保留签名，编辑签名包拒绝；不承诺 ZIP64 编辑 | CI `tests/ooxml.rs::signed_packages_allow_exact_export_but_reject_edits`; CI `tests/ooxml.rs::utf16_edits_keep_encoding_and_can_be_reverted_byte_exactly` |
