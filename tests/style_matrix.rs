//! Keep the support matrix linked to actual regression entry points.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{collections::BTreeSet, fs, path::Path};

#[test]
fn style_matrix_tracks_stable_ids_and_real_regression_tests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let matrix = include_str!("../STYLE_MATRIX.md");
    let mut ids = BTreeSet::new();
    let groups = [
        ("CHR", 12),
        ("PAR", 11),
        ("PAG", 11),
        ("TBL", 7),
        ("OBJ", 7),
        ("REF", 8),
        ("FMT", 4),
        ("XML", 6),
    ];
    let states = ["有", "部分", "缺", "待核", "不适用"];

    for line in matrix.lines().filter(|line| line.starts_with("| ")) {
        let fields: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
        let id = fields[0];
        if id == "编号" || id == "---" {
            continue;
        }
        assert_eq!(fields.len(), 8, "incorrect column count: {id}");
        let (group, number) = id.split_once('-').expect("style ID needs a group and number");
        assert!(
            groups.iter().any(|(known, _)| *known == group)
                && number.len() == 2
                && number.bytes().all(|byte| byte.is_ascii_digit())
                && number != "00",
            "invalid style ID: {id}"
        );
        assert!(ids.insert(id), "duplicate style ID: {id}");
        assert!(!fields[1].is_empty() && !fields[6].is_empty(), "{id}");
        for field in &fields[2..5] {
            assert!(states.contains(field), "unknown status {field}: {id}");
        }
        assert!(
            fields[5] == "待验" || fields[5].starts_with("已验：["),
            "{id}: a desktop acceptance claim needs a link to evidence"
        );

        let evidence = fields[7];
        if evidence == "—" {
            assert!(!fields[2..5].contains(&"有"), "{id}: full support needs evidence");
            continue;
        }
        for entry in evidence.split("; ") {
            let (kind, target) = entry.split_once(" `").expect("test evidence label");
            assert!(matches!(kind, "CI" | "样本"), "{id}: unknown evidence type");
            let (path, function) = target
                .strip_suffix('`')
                .and_then(|entry| entry.split_once("::"))
                .expect("test reference");
            assert!(path.starts_with("tests/") && path.ends_with(".rs"), "{id}: {path}");
            assert!(
                !path.contains("..")
                    && function
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
                "{id}: invalid test reference"
            );
            let source = fs::read_to_string(root.join(path)).unwrap_or_else(|err| {
                panic!("{id}: cannot read {path}: {err}");
            });
            let signature = format!("fn {function}(");
            let (prefix, _) = source
                .split_once(&signature)
                .unwrap_or_else(|| panic!("{id}: missing {path}::{function}"));
            let attributes = prefix
                .lines()
                .rev()
                .map(str::trim)
                .skip_while(|line| line.is_empty())
                .take_while(|line| line.starts_with("#["))
                .collect::<Vec<_>>();
            assert!(attributes.contains(&"#[test]"), "{id}: not a test: {function}");
            let ignored = attributes.iter().any(|line| line.starts_with("#[ignore"));
            assert_eq!(ignored, kind == "样本", "{id}: wrong execution mode: {function}");
        }
    }

    for (group, stable_count) in groups {
        for number in 1..=stable_count {
            let required = format!("{group}-{number:02}");
            assert!(ids.contains(required.as_str()), "missing stable style ID: {required}");
        }
    }
}
