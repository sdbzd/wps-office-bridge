use craft_wordmodel::{Block, Blocks, Document};
use serde_json::{json, Value};
use std::path::Path;

fn tw(n: f32) -> i32 {
    (n * 20.0).round() as i32
}

fn geometry(doc: &Document) -> Vec<Value> {
    doc.body
        .iter()
        .filter_map(|block| block.as_table())
        .map(|table| {
            json!({
                "grid": table.grid.iter().copied().map(tw).collect::<Vec<_>>(),
                "rows": table.rows.iter().map(|row| json!({
                    "before": row.first_grid(), "after": row.grid_after(),
                    "height": row.props.height.map(tw),
                    "height_rule": row.props.height_rule,
                    "header": row.props.header,
                    "cant_split": row.props.cant_split,
                    "cells": row.cells.iter().map(|cell| json!({
                        "span": cell.span(), "width": cell.props.width.map(tw),
                        "merge": cell.props.vmerge, "valign": cell.props.valign,
                        "margins": cell.props.margins.map(|s| s.map(tw)),
                        "borders": cell.props.borders
                    })).collect::<Vec<_>>()
                })).collect::<Vec<_>>()
            })
        })
        .collect()
}

fn text(blocks: &Blocks, out: &mut Vec<String>) {
    for block in blocks {
        match block.as_ref() {
            Block::Para(p) if !p.text.trim().is_empty() => out.push(p.text.clone()),
            Block::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        text(&cell.blocks, out);
                    }
                }
            }
            _ => {}
        }
    }
}

fn check(name: &str, tables: &[Value]) {
    let rows: Vec<_> = tables
        .iter()
        .flat_map(|table| table["rows"].as_array().unwrap())
        .collect();
    let cells: Vec<_> = rows
        .iter()
        .flat_map(|row| row["cells"].as_array().unwrap())
        .collect();
    if name == "hbut-01.wps" {
        assert_eq!((tables.len(), rows.len(), cells.len()), (6, 63, 307));
        assert_eq!(tables.iter().map(|t| t["grid"].as_array().unwrap().len()).max(), Some(16));
        assert_eq!(rows.iter().map(|r| r["cells"].as_array().unwrap().len()).max(), Some(9));
        assert!(cells.iter().any(|c| c["merge"] == "continue"));
        assert!(cells.iter().any(|c| c["merge"] == "restart"));
        assert_eq!(rows[0]["cells"][1]["valign"], "center");
    }
    if name == "yantai-04.wps" {
        assert_eq!(tables[0]["grid"].as_array().unwrap().len(), 7);
        assert_eq!(cells[0]["margins"][1], 108);
    }
    let expected = match name {
        "guangan-03.wps" => Some(196),
        "ujs-paper.wps" => Some(24),
        _ => None,
    };
    if let Some(expected) = expected {
        let edges: usize = cells
            .iter()
            .filter_map(|c| c["borders"].as_object())
            .map(|b| b.values().filter(|v| !v.is_null()).count())
            .sum();
        assert_eq!(edges, expected, "{name}: explicit solid sides");
    }
}

fn main() {
    for arg in std::env::args_os().skip(1) {
        let path = Path::new(&arg);
        let name = path.file_name().and_then(|name| name.to_str()).unwrap();
        let bytes = std::fs::read(path).unwrap();
        let native = craft_doc_binary::read(&bytes).unwrap();
        let result = craft_docx::read(&craft_docx::write(&native).unwrap()).unwrap();
        let original = geometry(&native);
        let returned = geometry(&result);
        assert_eq!(original, returned, "{name}: table model differs after DOCX reread");
        let mut before = Vec::new();
        let mut after = Vec::new();
        text(&native.body, &mut before);
        text(&result.body, &mut after);
        assert!(before == after, "{name}: ordered nonempty paragraphs");
        if name == "hbut-01.wps" {
            assert_eq!((before.len(), before.iter().map(|s| s.chars().count()).sum::<usize>()), (209, 3590));
        }
        check(name, &original);
        println!("{name}: {} tables, {} nonempty paragraphs", original.len(), before.len());
    }
}
