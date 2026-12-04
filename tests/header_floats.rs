//! Optional integration checks against a public native WPS footer shape.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{env, fs, path::Path};

use wpsio::{
    HeaderFooterSlot, WpsDocument,
    float_layout::EmuRect,
    page_layout::{HeaderFloatHost, PlannedPage},
};

#[test]
#[ignore = "requires the native yantai-03.wps sample in WPSIO_NATIVE_SAMPLES"]
fn native_footer_shape_is_reused_on_each_page_with_its_measured_host() {
    let directory = env::var_os("WPSIO_NATIVE_SAMPLES").expect("set WPSIO_NATIVE_SAMPLES");
    let bytes = fs::read(Path::new(&directory).join("yantai-03.wps")).unwrap();
    let document = WpsDocument::from_bytes(&bytes).unwrap();
    let sections = document.read_binary_page_sections().unwrap();
    let setup = &sections[0].setup;
    let pages = [4, 5].map(|number| PlannedPage {
        section: 0,
        number,
        width: setup.width,
        height: setup.height,
        lines: Vec::new(),
    });
    let instances = document.read_binary_page_header_floats(&pages).unwrap();
    assert_eq!(
        instances
            .iter()
            .map(|shape| (
                shape.page,
                shape.slot,
                shape.anchor.shape_id,
                shape.anchor.cp
            ))
            .collect::<Vec<_>>(),
        [
            (0, HeaderFooterSlot::DefaultFooter, 2049, 497),
            (1, HeaderFooterSlot::DefaultFooter, 2049, 497),
        ]
    );
    for instance in instances {
        assert_eq!(instance.source, 497..499);
        assert!(instance.place(setup, None).unwrap().is_none());
        let body = setup
            .column_rectangles(instance.page.is_multiple_of(2))
            .unwrap()[0];
        let paragraph = EmuRect {
            top: setup.height - setup.margins.footer,
            bottom: setup.height - setup.margins.footer + 200,
            ..body
        };
        let host = HeaderFloatHost {
            paragraph: Some(paragraph),
            ..HeaderFloatHost::default()
        };
        let actual = instance.place(setup, Some(host)).unwrap().unwrap();
        assert_eq!(actual.page, instance.page);
        assert_eq!(
            actual.placed,
            instance
                .anchor
                .place(body, paragraph, instance.page.is_multiple_of(2))
                .unwrap()
        );
    }
}
