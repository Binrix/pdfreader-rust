//! A file with notes and comments that hang together the way Acrobat writes them: with windows,
//! answers, states, rich text, groups, and the structure for screen readers.
//!
//! Each word that ends with a number belongs to the annotation at that place in the list of its
//! page, so that it can be looked for after a change.

use std::sync::Arc;

use crate::pdf::PdfBuilder;

/// The places of the annotations on the first page. A note with everything that there can be.
pub const NOTE: usize = 1;
/// One without a picture, whose window is not in the list.
pub const BARE_NOTE: usize = 6;
/// A highlight with a comment and an answer.
pub const HIGHLIGHT: usize = 7;
/// Text that is to be replaced by the one of a sign for that.
pub const STRIKE_OUT: usize = 10;
pub const HIDDEN_NOTE: usize = 12;
/// One that nobody is to change, and one of which that is only so for the text.
pub const LOCKED_NOTE: usize = 13;
pub const LOCKED_TEXT: usize = 14;
/// A highlight without a picture, and without a color.
pub const BARE_HIGHLIGHT: usize = 15;
/// How many there are.
pub const COUNT: usize = 16;

/// What the note says, each of these in several places.
pub const NOTE_WORDS: [&str; 5] = ["note1", "rich1", "window1", "private1", "spoken1"];
/// What else belongs to it: its answers, and a part of its picture.
pub const ANSWER_WORDS: [&str; 5] = ["answer3", "rich3", "window4", "Accepted5", "drawing1"];
/// What the other ones say.
pub const BARE_WORDS: [&str; 2] = ["Grün6", "window6"];
pub const HIGHLIGHT_WORDS: [&str; 3] = ["comment7", "window8", "answer9"];
pub const STRIKE_OUT_WORDS: [&str; 1] = ["replacement11"];
pub const OTHER_WORDS: [&str; 5] = ["link0", "hidden12", "locked13", "locked14", "bare15"];

/// Where the note is, as left, bottom, right and top side.
pub const NOTE_RECT: [f32; 4] = [40.0, 300.0, 64.0, 324.0];
/// Where the one without a picture is. Its area is as large as some programs make it.
pub const BARE_RECT: [f32; 4] = [100.0, 300.0, 280.0, 324.0];

/// Writes a text string in Unicode.
pub fn unicode(text: &str) -> String {
    let units = text.encode_utf16().map(|unit| format!("{unit:04X}"));
    format!("<FEFF{}>", units.collect::<String>())
}

/// Writes the file. Its first page has more `entries`, such as `/Rotate`; the second one is empty.
pub fn file(entries: &str) -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let tree = b.reserve();
    let [page, other, root, element] = [0; 4].map(|_| b.reserve());
    let ids: Vec<u32> = (0..COUNT).map(|_| b.reserve()).collect();
    let id = |index: usize| format!("{} 0 R", ids[index]);
    let rect =
        |[left, bottom, right, top]: [f32; 4]| format!("/Rect [{left} {bottom} {right} {top}]");
    let line = |bottom: u32| {
        let (left, right, top) = (40, 200, bottom + 14);
        format!(
            "/Rect [{left} {bottom} {right} {top}] \
             /QuadPoints [{left} {top} {right} {top} {left} {bottom} {right} {bottom}]"
        )
    };
    let picture = b.add_stream_with(
        "/Type /XObject /Subtype /Form /BBox [0 0 24 24]",
        "0 1 1 rg 0 0 24 24 re f % drawing1",
    );
    let dates = "/M (D:20261224120000+01'00') /CreationDate (D:20261224110000+01'00')";
    let rich = |word: &str| {
        format!(
            "/RC (<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\">\
             <p dir=\"ltr\"><span>{word}</span></p></body>)"
        )
    };
    let window = |parent: usize, word: &str| {
        let parent = id(parent);
        format!(
            "<< /Type /Annot /Subtype /Popup /Rect [300 250 480 350] /Parent {parent} /Open false \
             /F 28 /Contents ({word}) >>"
        )
    };
    let text = "/Type /Annot /Subtype /Text";
    b.set(
        ids[0],
        "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /URI /URI (link0) >> >>",
    );
    b.set(
        ids[NOTE],
        format!(
            "<< {text} {} /P {page} 0 R /F 28 /Name /Comment /C [0 1 1] /T (Anna) \
             /Subj (Sticky Note) /NM (id-1) {dates} /Contents (First note1\\rSecond line) {} \
             /Popup {} /StructParent 1 /ACME_Copy << /Text (private1) >> /AP << /N {picture} 0 R >> >>",
            rect(NOTE_RECT),
            rich("rich1"),
            id(2)
        ),
    );
    b.set(ids[2], window(NOTE, "window1"));
    b.set(
        ids[3],
        format!(
            "<< {text} {} /F 30 /IRT {} /RT /R /T (Ben) {dates} /Contents (answer3) {} /Popup {} >>",
            rect(NOTE_RECT),
            id(NOTE),
            rich("rich3"),
            id(4)
        ),
    );
    b.set(ids[4], window(3, "window4"));
    b.set(
        ids[5],
        format!(
            "<< {text} {} /F 30 /IRT {} /T (Anna) /StateModel (Review) /State (Accepted5) >>",
            rect(NOTE_RECT),
            id(3)
        ),
    );
    let lost_window = b.add(window(BARE_NOTE, "window6"));
    b.set(
        ids[BARE_NOTE],
        format!(
            "<< {text} {} /F 28 /Contents {} /Popup {lost_window} 0 R >>",
            rect(BARE_RECT),
            unicode("Grün6 – 漢字 🙂")
        ),
    );
    b.set(
        ids[HIGHLIGHT],
        format!(
            "<< /Type /Annot /Subtype /Highlight {} /F 4 /C [1 1 0] /T (Anna) \
             /Contents (comment7) /Popup {} >>",
            line(200),
            id(8)
        ),
    );
    b.set(ids[8], window(HIGHLIGHT, "window8"));
    b.set(
        ids[9],
        format!(
            "<< {text} {} /F 30 /IRT {} /T (Ben) /Contents (answer9) >>",
            rect(NOTE_RECT),
            id(HIGHLIGHT)
        ),
    );
    b.set(
        ids[STRIKE_OUT],
        format!(
            "<< /Type /Annot /Subtype /StrikeOut {} /F 4 /C [1 0 0] /IRT {} /RT /Group \
             /IT /StrikeOutTextEdit >>",
            line(170),
            id(11)
        ),
    );
    b.set(
        ids[11],
        "<< /Type /Annot /Subtype /Caret /Rect [200 168 208 176] /F 4 /C [0 0 1] /T (Anna) \
         /Contents (replacement11) /IT /Replace >>",
    );
    let simple = |left: u32, flags: u32, word: &str| {
        let right = left + 20;
        format!(
            "<< {text} /Rect [{left} 100 {right} 120] /F {flags} /C [1 0.5 0.5] /Contents ({word}) >>"
        )
    };
    b.set(ids[HIDDEN_NOTE], simple(40, 2, "hidden12"));
    b.set(ids[LOCKED_NOTE], simple(80, 156, "locked13"));
    b.set(ids[LOCKED_TEXT], simple(120, 540, "locked14"));
    b.set(
        ids[BARE_HIGHLIGHT],
        format!(
            "<< /Type /Annot /Subtype /Highlight {} /F 4 /Contents (bare15) >>",
            line(140)
        ),
    );

    let list: Vec<String> = (0..COUNT).map(id).collect();
    let list = list.join(" ");
    let size = "/Type /Page /MediaBox [0 0 300 400]";
    b.set(
        page,
        format!("<< {size} /Parent {tree} 0 R /StructParents 0 /Annots [{list}] {entries} >>"),
    );
    b.set(other, format!("<< {size} /Parent {tree} 0 R >>"));
    b.set(
        root,
        format!("<< /K {element} 0 R /ParentTree << /Nums [1 {element} 0 R] >> >>"),
    );
    b.set(
        element,
        format!(
            "<< /S /Annot /Alt (spoken1) /P {root} 0 R \
             /K << /Type /OBJR /Pg {page} 0 R /Obj {} >> >>",
            id(NOTE)
        ),
    );
    b.finish(
        tree,
        &[page, other],
        &format!("/MarkInfo << /Marked true >> /StructTreeRoot {root} 0 R"),
    )
}
