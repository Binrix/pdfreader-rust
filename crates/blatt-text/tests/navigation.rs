use std::sync::Arc;

use blatt_testkit::pdf::{PdfBuilder, letter_page};
use blatt_text::{Destination, Fit, Point, Target, TextDocument};

/// Four empty pages with an outline, named destinations, page labels and links.
fn sample() -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let pages = b.reserve();
    let font = b.add_helvetica();
    let empty = b.add_stream("");
    let p: Vec<u32> = (0..4).map(|_| b.reserve()).collect();
    let annots = b.add(format!(
        "[<< /Type /Annot /Subtype /Link /Rect [72 600 200 620] /Dest [{} 0 R /Fit] >> \
          << /Type /Annot /Subtype /Link /Rect [72 560 200 580] \
             /A << /S /URI /URI (https://example.org/) >> >> \
          << /Type /Annot /Subtype /Text /Rect [0 0 10 10] >>]",
        p[3]
    ));
    for (i, &num) in p.iter().enumerate() {
        let extra = if i == 0 {
            format!("/Annots {annots} 0 R")
        } else {
            String::new()
        };
        b.set(num, letter_page(pages, font, empty, &extra));
    }

    let outlines = b.reserve();
    let [ch1, sec11, sec12, web, broken, overview] = [(); 6].map(|_| b.reserve());
    b.set(
        outlines,
        format!("<< /Type /Outlines /First {ch1} 0 R /Last {overview} 0 R /Count 6 >>"),
    );
    b.set(
        ch1,
        format!(
            "<< /Title (Kapitel 1) /Parent {outlines} 0 R /Next {web} 0 R \
             /First {sec11} 0 R /Last {sec12} 0 R /Count 2 /Dest [{} 0 R /XYZ 72 700 0] >>",
            p[0]
        ),
    );
    b.set(
        sec11,
        format!("<< /Title (Abschnitt 1.1) /Parent {ch1} 0 R /Next {sec12} 0 R /Dest (sec11) >>"),
    );
    b.set(
        sec12,
        format!(
            "<< /Title (Abschnitt 1.2) /Parent {ch1} 0 R /Prev {sec11} 0 R \
             /A << /S /GoTo /D /old >> >>"
        ),
    );
    b.set(
        web,
        format!(
            "<< /Title (Web) /Parent {outlines} 0 R /Next {broken} 0 R \
             /A << /S /URI /URI (https://example.org/) >> >>"
        ),
    );
    b.set(
        broken,
        format!(
            "<< /Title (Kaputt) /Parent {outlines} 0 R /Next {overview} 0 R /Dest [999 0 R /Fit] >>"
        ),
    );
    // UTF-16 title, and a `/Next` that loops back to the first item.
    b.set(
        overview,
        format!(
            "<< /Title <FEFF00DC0062006500720073006900630068007400> /Parent {outlines} 0 R \
             /Next {ch1} 0 R /Dest [{} 0 R /FitR 100 100 300 200] /Count -1 >>",
            p[1]
        ),
    );

    let name_leaf = b.add(format!(
        "<< /Limits [(sec11) (sec11)] /Names [(sec11) << /D [{} 0 R /FitH 500] >>] >>",
        p[1]
    ));
    let extra = format!(
        "/Outlines {outlines} 0 R \
         /Names << /Dests << /Kids [{name_leaf} 0 R] >> >> \
         /Dests << /old [{} 0 R /Fit] >> \
         /PageLabels << /Nums [0 << /S /r >> 2 << /S /D /P (A-) /St 5 >>] >>",
        p[2]
    );
    b.finish(pages, &p, &extra)
}

fn dest(page: usize, at: Option<(f32, f32)>, fit: Fit) -> Option<Target> {
    Some(Target::Dest(Destination {
        page,
        at: at.map(|(x, y)| Point { x, y }),
        fit,
    }))
}

#[test]
fn reads_the_outline_with_all_kinds_of_targets() {
    let doc = TextDocument::open(sample()).unwrap();
    let outline = doc.outline();
    let titles: Vec<&str> = outline.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, ["Kapitel 1", "Web", "Kaputt", "Übersicht"]);

    let ch1 = &outline[0];
    assert!(ch1.open);
    // XYZ 72 700 on a 792-point page: 92 points from the top; zoom 0 means "keep".
    assert_eq!(
        ch1.target,
        dest(0, Some((72.0, 92.0)), Fit::Xyz { zoom: None })
    );
    assert_eq!(ch1.children.len(), 2);
    assert_eq!(ch1.children[0].title, "Abschnitt 1.1");
    assert_eq!(
        ch1.children[0].target,
        dest(1, Some((0.0, 292.0)), Fit::Width)
    );
    assert_eq!(ch1.children[1].target, dest(2, None, Fit::Page));

    assert_eq!(
        outline[1].target,
        Some(Target::Uri("https://example.org/".into()))
    );
    assert_eq!(outline[2].target, None);

    let overview = &outline[3];
    assert!(!overview.open);
    let Some(Target::Dest(d)) = &overview.target else {
        panic!("{overview:?}");
    };
    let Fit::Rect(r) = d.fit else {
        panic!("{d:?}");
    };
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (100.0, 592.0, 300.0, 692.0));
    assert_eq!(d.at, Some(Point { x: 100.0, y: 592.0 }));
}

#[test]
fn resolves_named_destinations_from_both_sources() {
    let doc = TextDocument::open(sample()).unwrap();
    assert_eq!(doc.named_destination("sec11").unwrap().page, 1);
    assert_eq!(doc.named_destination("old").unwrap().page, 2);
    assert_eq!(doc.named_destination("missing"), None);
}

#[test]
fn computes_page_labels() {
    let doc = TextDocument::open(sample()).unwrap();
    assert_eq!(doc.page_labels().unwrap(), ["i", "ii", "A-5", "A-6"]);
}

#[test]
fn reads_link_annotations() {
    let doc = TextDocument::open(sample()).unwrap();
    let links = doc.links(0).unwrap();
    assert_eq!(links.len(), 2);
    let r = links[0].rect;
    assert_eq!((r.x0, r.y0, r.x1, r.y1), (72.0, 172.0, 200.0, 192.0));
    assert_eq!(links[0].target, dest(3, None, Fit::Page).unwrap());
    assert_eq!(links[1].target, Target::Uri("https://example.org/".into()));
    assert!(doc.links(1).unwrap().is_empty());
    assert!(doc.links(4).is_err());
}

#[test]
fn documents_without_navigation_give_empty_results() {
    let mut b = PdfBuilder::default();
    let pages = b.reserve();
    let font = b.add_helvetica();
    let empty = b.add_stream("");
    let p = b.add(letter_page(pages, font, empty, ""));
    let doc = TextDocument::open(b.finish(pages, &[p], "")).unwrap();
    assert!(doc.outline().is_empty());
    assert_eq!(doc.page_labels(), None);
    assert!(doc.links(0).unwrap().is_empty());
    assert_eq!(doc.named_destination("x"), None);
}
