use wpsio::fld::{extract_field_spans, extract_fields};

#[test]
fn raw_utf16_field_spans_keep_nested_field_boundaries() {
    let source = "👩\u{13}A\u{13}💡\u{14}B\u{15}C\u{14}表🀄\u{15}";
    let fields = extract_field_spans(source);
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].field, 2..16);
    assert_eq!(fields[0].instruction, 3..11);
    assert_eq!(fields[0].result, Some(12..15));
    assert_eq!(fields[0].text.instruction, "AC");
    assert_eq!(fields[0].text.result, "表🀄");
    assert_eq!(fields[1].field, 4..10);
    assert_eq!(fields[1].instruction, 5..7);
    assert_eq!(fields[1].result, Some(8..9));
    assert_eq!(extract_fields(source), fields.into_iter().map(|span| span.text).collect::<Vec<_>>());
}

#[test]
fn absent_and_empty_field_results_have_distinct_ranges() {
    let fields = extract_field_spans("\u{13}A\u{15}\u{13}B\u{14}\u{15}\u{13}C");
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0].instruction, 1..2);
    assert_eq!(fields[0].result, None);
    assert_eq!(fields[1].instruction, 4..5);
    assert_eq!(fields[1].result, Some(6..6));
}
