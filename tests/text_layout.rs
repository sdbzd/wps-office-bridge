//! Regression fonts have synthetic rectangular glyphs, with different em sizes.
#![allow(clippy::unwrap_used)]

use wpsio::text_layout::{
    FontStack, KinsokuRules, RubyAlignment, RubyMetrics, ShapingFont, TextDirection,
    WarichuBrackets, layout_ruby, layout_warichu, line_breaks_with_kinsoku,
};

const FONTS: [ShapingFont<'static>; 2] = [
    ShapingFont {
        data: include_bytes!("fixtures/text-layout/primary.ttf"),
        face_index: 0,
    },
    ShapingFont {
        data: include_bytes!("fixtures/text-layout/fallback.ttf"),
        face_index: 0,
    },
];

#[test]
fn fallback_fonts_share_emu_scale_and_preserve_graphemes_and_visual_order() {
    let fonts = FontStack::new(&FONTS, TextDirection::Auto, None).unwrap();
    let measured = fonts.shape("A中文B", 1000).unwrap();
    let runs = measured
        .runs
        .iter()
        .map(|run| (run.bytes.clone(), run.font))
        .collect::<Vec<_>>();
    assert_eq!(runs, [(0..1, 0), (1..7, 1), (7..8, 0)]);
    assert_eq!(measured.advance, 3000);
    assert!(
        measured
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .all(|glyph| glyph.id != 0)
    );

    let mark = fonts.shape("a\u{0301}", 1000).unwrap();
    assert_eq!(mark.runs.len(), 1);
    assert_eq!(mark.runs[0].font, 1);
    assert_eq!(mark.runs[0].bytes, 0..3);
    assert_eq!(mark.advance, 500);
    let bidi = fonts.shape("AאבB", 1000).unwrap();
    let rtl = &bidi.runs[1];
    assert_eq!(rtl.direction, TextDirection::RightToLeft);
    assert_eq!(rtl.font, 1);
    assert!(rtl.glyphs[0].cluster > rtl.glyphs[1].cluster);

    let vertical = FontStack::new(&FONTS, TextDirection::TopToBottom, Some("zh-CN")).unwrap();
    let glyphs = vertical.shape("中文", 1000).unwrap();
    assert_eq!(glyphs.runs[0].direction, TextDirection::TopToBottom);
    assert!(glyphs.advance > 0);
}

#[test]
fn chinese_constraints_apply_to_the_fitted_line_and_keep_hard_breaks() {
    let fonts = FontStack::new(&FONTS, TextDirection::LeftToRight, Some("zh-CN")).unwrap();
    let custom = KinsokuRules {
        prohibited_start: "文",
        prohibited_end: "",
        keep_chinese_pairs: false,
    };
    let first = fonts.fit_line("中文汉", 1000, 1200, custom).unwrap();
    assert_eq!(first.consumed, "中文".len());
    assert!(first.overflow);
    let unconstrained = fonts
        .fit_line("中文汉", 1000, 1200, KinsokuRules::default())
        .unwrap();
    assert_eq!(unconstrained.consumed, "中".len());
    assert!(!unconstrained.overflow);

    let rules = KinsokuRules::simplified_chinese();
    let text = "中\n。中——文……汉";
    let breaks = line_breaks_with_kinsoku(text, rules);
    assert!(
        breaks
            .iter()
            .any(|point| point.byte == "中\n".len() && point.mandatory)
    );
    assert!(!breaks.iter().any(|point| point.byte == "中\n。中—".len()));
}

#[test]
fn custom_kinsoku_prohibits_the_entire_trailing_grapheme() {
    let fonts = FontStack::new(&FONTS, TextDirection::LeftToRight, Some("zh-CN")).unwrap();
    let custom = KinsokuRules {
        prohibited_start: "",
        prohibited_end: "中",
        keep_chinese_pairs: false,
    };
    // The default legal break is after one complete CJK grapheme. An
    // attached selector or combining mark must not mask its forbidden base.
    for suffix in ["", "\u{fe00}", "\u{e0100}", "\u{0301}"] {
        let cluster = format!("中{suffix}");
        let text = format!("{cluster}文");
        let boundary = cluster.len();
        let default_breaks = line_breaks_with_kinsoku(&text, KinsokuRules::default());
        assert!(
            default_breaks
                .iter()
                .any(|point| point.byte == boundary && !point.mandatory),
            "fixture must allow a break after {cluster:?}"
        );
        // Preserve literal edge rules as well (custom rule sets are public).
        if !suffix.is_empty() {
            let literal_tail = KinsokuRules {
                prohibited_end: suffix,
                ..custom
            };
            assert!(
                !line_breaks_with_kinsoku(&text, literal_tail)
                    .iter()
                    .any(|point| point.byte == boundary)
            );
        }
        let constrained = line_breaks_with_kinsoku(&text, custom);
        assert!(
            !constrained.iter().any(|point| point.byte == boundary),
            "prohibited grapheme edge was admitted: {cluster:?}"
        );
        let width = fonts.shape(&cluster, 1000).unwrap().advance;
        let plain = fonts
            .fit_line(&text, 1000, width, KinsokuRules::default())
            .unwrap();
        assert_eq!(plain.consumed, boundary);
        assert!(!plain.overflow);
        let prohibited = fonts.fit_line(&text, 1000, width, custom).unwrap();
        assert_eq!(prohibited.consumed, text.len());
        assert!(prohibited.overflow);

        // Explicit newlines still win over any optional line-end restriction.
        let hard = format!("{cluster}\n文");
        let consumed = boundary + 1;
        let hard_breaks = line_breaks_with_kinsoku(&hard, custom);
        assert!(
            hard_breaks
                .iter()
                .any(|point| point.byte == consumed && point.mandatory)
        );
        let hard_fit = fonts
            .fit_line(&hard, 1000, 20_000, custom)
            .unwrap();
        assert_eq!(hard_fit.consumed, consumed);
        assert!(!hard_fit.overflow);
    }
}

#[test]
fn ruby_and_warichu_measure_atomic_advance_and_source_positions() {
    let fonts = FontStack::new(&FONTS, TextDirection::LeftToRight, Some("zh-CN")).unwrap();
    let ruby = layout_ruby(
        "中文",
        "abc",
        &fonts,
        &fonts,
        RubyMetrics {
            base_em: 1000,
            annotation_em: 400,
            raise: None,
            alignment: RubyAlignment::Center,
        },
    )
    .unwrap();
    assert_eq!(ruby.advance, 2000);
    assert_eq!(ruby.parts[1].inline_offset, 700);
    assert_eq!(
        ruby.parts[1].cross_offset - ruby.parts[1].text.descent,
        ruby.parts[0].text.ascent
    );
    assert!(ruby.ascent > 1000);

    let distributed = layout_ruby(
        "中文",
        "abc",
        &fonts,
        &fonts,
        RubyMetrics {
            base_em: 1000,
            annotation_em: 400,
            raise: Some(700),
            alignment: RubyAlignment::DistributeLetter,
        },
    )
    .unwrap();
    assert_eq!(distributed.parts[1].text.advance, distributed.advance);
    assert_eq!(distributed.parts[1].inline_offset, 0);
    assert_eq!(distributed.parts[1].cross_offset, 700);

    let double = layout_warichu(
        "中文汉字",
        &fonts,
        1000,
        WarichuBrackets::Round,
        KinsokuRules::simplified_chinese(),
    )
    .unwrap();
    assert_eq!(double.advance, 2000);
    assert_eq!(double.parts.len(), 4);
    assert_eq!(double.parts[0].text.runs[0].bytes, 0..6);
    assert_eq!(double.parts[1].text.runs[0].bytes, 6..12);
    assert_eq!(double.parts[1].text.runs[0].glyphs[0].cluster, 6);
    assert!(double.parts[0].cross_offset > double.parts[1].cross_offset);
}

#[test]
fn binary_float_collisions_relocate_contours_and_remeasure_wrapped_text() {
    use wpsio::float_layout::{
        AnchorOffset, AnchorPosition, CollisionFloat, EmuRect, WrapInsets, WrapMode, WrapSide,
        resolve_float_collisions, wrap_line,
    };
    use wpsio::{BinaryAnchorStory, BinaryFloatingAnchor};

    let frame = EmuRect {
        left: 0,
        top: 0,
        right: 4000,
        bottom: 1500,
    };
    let anchor = |top| BinaryFloatingAnchor {
        cp: 0,
        story: BinaryAnchorStory::Main,
        shape_id: 1025,
        bounds_twips: (0, 0, 3, 1),
        anchor_locked: false,
        horizontal: AnchorPosition {
            relative_from: "column".into(),
            offset: AnchorOffset::Emu(1000),
        },
        vertical: AnchorPosition {
            relative_from: "paragraph".into(),
            offset: AnchorOffset::Emu(top),
        },
        mode: WrapMode::Tight,
        side: WrapSide::Both,
        distances: WrapInsets::default(),
        polygon: vec![(0, 0), (11340, 0), (11340, 21600), (0, 21600)],
        behind_text: false,
        allow_overlap: false,
        layout_in_cell: true,
        stacking_order: None,
    };
    let placement = |top| {
        let anchor = anchor(top);
        CollisionFloat {
            placed: anchor.place(frame, frame, true).unwrap(),
            allow_overlap: anchor.allow_overlap,
            vertical_limit: 0..frame.bottom,
        }
    };
    let mut first = placement(0);
    first.allow_overlap = true;
    let mut overlaps = placement(400);
    overlaps.allow_overlap = true;
    let allowed = resolve_float_collisions(&[first.clone(), overlaps]);
    assert_eq!(allowed[1].as_ref().unwrap().object.top, 400);

    let resolved = resolve_float_collisions(&[first, placement(400), placement(600)]);
    let second = resolved[1].as_ref().unwrap();
    assert_eq!(second.object.top, 635);
    assert_eq!(second.exclusion.top, 635);
    assert!(resolved[2].is_none());
    let floats = [resolved[0].clone().unwrap(), second.clone()];
    let spans = wrap_line(0..4000, 650..700, &floats);
    assert_eq!(spans, [0..1000, 2000..4000]);

    let fonts = FontStack::new(&FONTS, TextDirection::LeftToRight, Some("zh-CN")).unwrap();
    let line = fonts
        .fit_wrapped_line(
            "中文汉字",
            1000,
            0..4000,
            650..700,
            &floats,
            KinsokuRules::simplified_chinese(),
        )
        .unwrap();
    assert_eq!(line.consumed, 9);
    assert_eq!(line.fragments[0].text.runs[0].bytes, 0..3);
    assert_eq!(line.fragments[1].left, 2000);
    assert_eq!(line.fragments[1].text.runs[0].bytes, 3..9);
    let after = fonts
        .fit_wrapped_line(
            "中文汉字",
            1000,
            0..4000,
            1300..1350,
            &floats,
            KinsokuRules::simplified_chinese(),
        )
        .unwrap();
    assert_eq!(after.consumed, 12);
    assert_eq!(after.fragments.len(), 1);
}
