use wpsio::stsh::{BinaryStyleKind, BinaryStyleLink, standard_style_metadata};

fn sample_sheet(base_size: u16, linked_slot: u16) -> Vec<u8> {
    let mut bytes = vec![0; 20];
    bytes[0..2].copy_from_slice(&18_u16.to_le_bytes());
    bytes[2..4].copy_from_slice(&3_u16.to_le_bytes());
    bytes[4..6].copy_from_slice(&base_size.to_le_bytes());
    for (id, kind, next, link, flags) in [(0, 1, 0_u16, linked_slot, 0x1000_u16), (2, 2, 2, 0, 0_u16)] {
        if id == 2 {
            bytes.extend_from_slice(&[0, 0]); // empty slot 1
        }
        let mut record = vec![0; usize::from(base_size)];
        record[2..4].copy_from_slice(&(0xfff0_u16 | kind).to_le_bytes());
        record[4..6].copy_from_slice(&(next << 4).to_le_bytes());
        record[8..10].copy_from_slice(&flags.to_le_bytes());
        if base_size == 18 {
            // A high flag must not become part of the 12-bit link.
            record[10..12].copy_from_slice(&(0x1000 | link).to_le_bytes());
        }
        record.extend_from_slice(&[1, 0, b'S', 0, 0, 0]);
        bytes.extend_from_slice(&(base_size + 6).to_le_bytes());
        bytes.extend_from_slice(&record);
    }
    bytes
}

#[test]
fn standard_metadata_keeps_zero_next_and_optional_link_distinct() {
    for (base, first, second) in [
        (10, BinaryStyleLink::NotStored, BinaryStyleLink::NotStored),
        (18, BinaryStyleLink::Linked(2), BinaryStyleLink::Unlinked),
    ] {
        let sample = sample_sheet(base, 2);
        let metadata = standard_style_metadata(&sample).ok().flatten().unwrap_or_default();
        assert_eq!(metadata.len(), 2);
        assert_eq!(metadata[0].istd, 0);
        assert_eq!(metadata[0].name, "S");
        assert_eq!(metadata[0].kind, BinaryStyleKind::Paragraph);
        assert_eq!(metadata[0].next_paragraph_style, Some(0));
        assert_eq!(metadata[0].linked_style, first);
        assert!(metadata[0].quick_style);
        assert_eq!(metadata[1].istd, 2);
        assert_eq!(metadata[1].kind, BinaryStyleKind::Character);
        assert_eq!(metadata[1].next_paragraph_style, None);
        assert_eq!(metadata[1].linked_style, second);
        assert!(!metadata[1].quick_style);
        assert!(standard_style_metadata(&sample[..sample.len() - 1]).is_err());
    }
}

#[test]
fn proprietary_header_is_not_reinterpreted_as_standard_metadata() {
    let mut header = vec![0; 0x430];
    header[0..2].copy_from_slice(&0x426_u16.to_le_bytes());
    header[2..4].copy_from_slice(&0x0a_u16.to_le_bytes());
    assert_eq!(standard_style_metadata(&header).ok(), Some(None));
}

#[test]
fn empty_standard_sheet_differs_from_a_truncated_header() {
    let mut header = vec![0; 20];
    header[0..2].copy_from_slice(&18_u16.to_le_bytes());
    header[4..6].copy_from_slice(&10_u16.to_le_bytes());
    assert_eq!(standard_style_metadata(&header).ok(), Some(Some(vec![])));
    assert!(standard_style_metadata(&header[..18]).is_err());
}
