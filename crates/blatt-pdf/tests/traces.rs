//! Deletes and moves pages, and looks for what the rest of the file still says about them.

use std::collections::BTreeSet;
use std::sync::Arc;

use blatt_pdf::{Changes, Original, Page, PdfFile};
use blatt_testkit::pdf::PdfBuilder;
use blatt_text::{Fit, OutlineItem, Target, TextDocument};
use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, MaybeRef, ObjRef, Object};

/// A file with a word of its own for each page, wherever a file can have words about a page. The
/// word is the name of the place and the number of the page.
struct Book {
    b: PdfBuilder,
    tree: u32,
    pages: Vec<u32>,
    contents: Vec<u32>,
    /// More entries of each page, and of the catalog.
    entries: Vec<String>,
    catalog: String,
}

impl Book {
    fn new(count: usize) -> Self {
        let mut b = PdfBuilder::default();
        let tree = b.reserve();
        b.add_helvetica();
        let pages: Vec<u32> = (0..count).map(|_| b.reserve()).collect();
        let contents = (0..count).map(|_| b.reserve()).collect();
        Self {
            b,
            tree,
            pages,
            contents,
            entries: vec![String::new(); count],
            catalog: String::new(),
        }
    }

    fn page(&self, page: usize) -> String {
        format!("{} 0 R", self.pages[page])
    }

    /// Writes the file; every page has `annotations` as well.
    fn finish(mut self, annotations: &[&[u32]]) -> Arc<[u8]> {
        for (i, (page, content)) in self.pages.iter().zip(&self.contents).enumerate() {
            let text =
                format!("/Span << /MCID 0 >> BDC BT /F 12 Tf 20 50 Td (content{i}) Tj ET EMC");
            let text = format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len());
            self.b.set(*content, text);
            let all = annotations.get(i).copied().unwrap_or_default();
            let all: Vec<String> = all.iter().map(|id| format!("{id} 0 R")).collect();
            let entries = &self.entries[i];
            let resources = match entries.contains("/Resources") {
                true => "",
                false => "/Resources << /Font << /F 2 0 R >> >>",
            };
            self.b.set(
                *page,
                format!(
                    "<< /Type /Page /Parent {} 0 R /MediaBox [0 0 200 {}] /Contents {content} 0 R \
                     {resources} /Annots [{}] {entries} >>",
                    self.tree,
                    100 + i,
                    all.join(" ")
                ),
            );
        }
        self.b.finish(self.tree, &self.pages, &self.catalog)
    }
}

fn order(sources: &[usize]) -> Changes {
    Changes {
        pages: sources.iter().copied().map(Page::new).collect(),
        ..Changes::default()
    }
}

fn open(file: impl Into<Arc<[u8]>>) -> Original {
    Original::open(&PdfFile::new(file)).unwrap()
}

fn rewritten(file: &Arc<[u8]>, sources: &[usize]) -> Arc<[u8]> {
    let original = open(Arc::clone(file));
    let changes = order(sources);
    let new = original.rewrite(&changes).unwrap();
    // Every reference leads to something, and nobody has to know what `null` means there.
    assert_eq!(original.rewrite(&changes).unwrap(), new, "always the same");
    new
}

fn parse(file: &Arc<[u8]>) -> Pdf {
    Pdf::new(Arc::new(Arc::clone(file))).unwrap()
}

/// Returns all strings, names and streams of a file as text.
fn everything(file: &Arc<[u8]>) -> String {
    fn collect(object: &Object<'_>, out: &mut String) {
        let mut add = |bytes: &[u8]| {
            let wide = bytes.strip_prefix(b"\xFE\xFF").map(|rest| {
                let units = rest.as_chunks::<2>().0.iter();
                units.map(|u| u16::from_be_bytes(*u)).collect::<Vec<_>>()
            });
            match wide {
                Some(units) => out.push_str(&String::from_utf16_lossy(&units)),
                None => out.push_str(&String::from_utf8_lossy(bytes)),
            }
            out.push('\n');
        };
        match object {
            Object::String(text) => add(text.as_bytes()),
            Object::Name(name) => add(name.as_ref()),
            Object::Stream(stream) => {
                add(&stream.decoded().unwrap());
                collect(&Object::Dict(stream.dict().clone()), out);
            }
            Object::Array(array) => array.raw_iter().for_each(|item| {
                if let MaybeRef::NotRef(item) = item {
                    collect(&item, out);
                }
            }),
            Object::Dict(dict) => dict.entries().for_each(|(key, value)| {
                collect(&Object::Name(key), out);
                if let MaybeRef::NotRef(value) = value {
                    collect(&value, out);
                }
            }),
            _ => {}
        }
    }
    let mut out = String::from_utf8_lossy(file).into_owned();
    for object in parse(file).objects() {
        collect(&object, &mut out);
    }
    out
}

/// Returns the numbers of the pages whose `word` is still in the file.
fn left(file: &Arc<[u8]>, word: &str) -> Vec<usize> {
    let all = everything(file);
    let numbers = (0..9).filter(|i| all.contains(&format!("{word}{i}")));
    numbers.collect()
}

fn text(file: &Arc<[u8]>) -> TextDocument {
    TextDocument::open(&PdfFile::new(Arc::clone(file))).unwrap()
}

/// Returns the outline as titles with the pages they lead to, and those below them in brackets.
fn outline(file: &Arc<[u8]>) -> String {
    fn write(items: &[OutlineItem]) -> String {
        let item = |item: &OutlineItem| {
            let page = match &item.target {
                Some(Target::Dest(dest)) => format!("{}", dest.page),
                _ => "-".into(),
            };
            let below = match item.children.is_empty() {
                true => String::new(),
                false => format!(
                    "{}({})",
                    if item.open { "+" } else { "" },
                    write(&item.children)
                ),
            };
            format!("{}>{page}{below}", item.title)
        };
        items.iter().map(item).collect::<Vec<_>>().join(" ")
    }
    write(&text(file).outline())
}

/// The page that each link of a page leads to.
fn links(file: &Arc<[u8]>, page: usize) -> Vec<usize> {
    let links = text(file).links(page).unwrap().into_iter();
    let page = links.map(|link| match link.target {
        Target::Dest(dest) => dest.page,
        other => panic!("{other:?}"),
    });
    page.collect()
}

const LINK: &str = "/Type /Annot /Subtype /Link /Rect [10 10 90 20]";

/// Four pages. Each links to the next one, to the one after that by a name, and to the one before
/// with an action.
fn linked() -> Arc<[u8]> {
    let mut book = Book::new(4);
    let mut annotations = Vec::new();
    for i in 0..4 {
        let next = book.page((i + 1) % 4);
        let name = (i + 2) % 4;
        let before = book.page((i + 3) % 4);
        annotations.push(vec![
            book.b.add(format!(
                "<< {LINK} /Dest [{next} /Fit] /Contents (to{}) >>",
                (i + 1) % 4
            )),
            book.b.add(format!("<< {LINK} /Dest (name{name}) >>")),
            book.b.add(format!(
                "<< {LINK} /A << /S /GoTo /D [{before} /XYZ 0 9 0] >> >>"
            )),
        ]);
    }
    let names = (0..2).map(|i| format!("(name{i}) [{} /Fit]", book.page(i)));
    let low = book.b.add(format!(
        "<< /Limits [(name0) (name1)] /Names [{}] >>",
        names.collect::<String>()
    ));
    let names = (2..4).map(|i| format!("(name{i}) << /D [{} /Fit] >>", book.page(i)));
    let high = book.b.add(format!(
        "<< /Limits [(name2) (name3)] /Names [{}] >>",
        names.collect::<String>()
    ));
    let old = (0..4).map(|i| format!("/old{i} [{} /Fit]", book.page(i)));
    book.catalog = format!(
        "/Names << /Dests << /Kids [{low} 0 R {high} 0 R] >> >> /Dests << {} >> \
         /OpenAction [{} /Fit]",
        old.collect::<String>(),
        book.page(1)
    );
    let annotations: Vec<&[u32]> = annotations.iter().map(Vec::as_slice).collect();
    book.finish(&annotations)
}

#[test]
fn links_and_names_lead_to_the_same_pages_or_nowhere() {
    let file = linked();
    let all =
        |file: &Arc<[u8]>, count| (0..count).map(|page| links(file, page)).collect::<Vec<_>>();
    assert_eq!(all(&file, 4), [[1, 2, 3], [2, 3, 0], [3, 0, 1], [0, 1, 2]]);
    // Without page 1, and page 3 comes first: 3, 0, 2.
    let new = rewritten(&file, &[3, 0, 2]);
    assert_eq!(all(&new, 3), [vec![1, 2], vec![2, 0], vec![0, 1]]);
    for word in ["content", "name", "old"] {
        assert_eq!(left(&new, word), [0, 2, 3], "{word}");
    }
    assert_eq!(left(&new, "to"), [0, 3], "the link and what it says");
    assert!(!everything(&new).contains("OpenAction"));
    let doc = text(&new);
    assert_eq!(doc.named_destination("name3").unwrap().page, 0);
    assert_eq!(doc.named_destination("old2").unwrap().page, 2);
    assert_eq!(doc.named_destination("name1"), None);
    // Without anything to take out, names and links stay as they are.
    let new = rewritten(&file, &[3, 2, 1, 0]);
    assert_eq!(all(&new, 4), [[3, 2, 1], [0, 3, 2], [1, 0, 3], [2, 1, 0]]);
    assert!(everything(&new).contains("OpenAction"));
}

#[test]
fn links_that_count_the_pages_are_corrected() {
    let mut book = Book::new(3);
    let link = book.b.add(format!("<< {LINK} /Dest [2 /XYZ 0 50 0] >>"));
    let jump = book
        .b
        .add(format!("<< {LINK} /A << /S /GoTo /D [1 /Fit] >> >>"));
    let root = book.b.reserve();
    let entry = book.b.add(format!(
        "<< /Title (Last) /Parent {root} 0 R /Dest [2 /Fit] >>"
    ));
    book.b.set(
        root,
        format!("<< /First {entry} 0 R /Last {entry} 0 R /Count 1 >>"),
    );
    book.catalog = format!("/Outlines {root} 0 R /Dests << /end [2 /Fit] >>");
    let file = book.finish(&[&[link, jump]]);
    let original = open(Arc::clone(&file));
    // Appended, they would lead to the wrong pages.
    assert!(original.needs_rewrite(&order(&[2, 0, 1])));
    assert!(!original.needs_rewrite(&Changes::none(3)));
    // The same if only a name does, which is in the catalog itself.
    let mut named = Book::new(2);
    named.catalog = "/Dests << /end [1 /Fit] >>".into();
    let named = open(named.finish(&[]));
    assert!(named.needs_rewrite(&order(&[1, 0])));
    let moved = open(linked());
    assert!(!moved.needs_rewrite(&order(&[3, 2, 1, 0])));

    let new = rewritten(&file, &[2, 0, 1]);
    assert_eq!(links(&new, 1), [0, 2]);
    assert_eq!(outline(&new), "Last>0");
    assert_eq!(text(&new).named_destination("end").unwrap().page, 0);
    let new = rewritten(&file, &[1, 0]);
    assert_eq!(links(&new, 1), [0]);
    assert_eq!(
        (outline(&new).as_str(), left(&new, "content")),
        ("", vec![0, 1])
    );
}

#[test]
fn entries_of_the_outline_go_with_their_pages() {
    // 0 One+ (1 (2 3) "part" (4 5)), web, 6 End
    let mut book = Book::new(7);
    let ids: Vec<u32> = (0..10).map(|_| book.b.reserve()).collect();
    let [root, one, a, b, c, part, d, e, web, end] = ids[..] else {
        unreachable!();
    };
    let to = |page: usize| format!("/Dest [{} /XYZ 0 9 0]", book.page(page));
    let items = [
        (
            one,
            root,
            "title0",
            to(0),
            [None, Some(web)],
            Some((a, part, 4)),
        ),
        (
            a,
            one,
            "title1",
            to(1),
            [None, Some(part)],
            Some((b, c, -2)),
        ),
        (b, a, "title2", to(2), [None, Some(c)], None),
        (c, a, "title3", to(3), [Some(b), None], None),
        (
            part,
            one,
            "part",
            String::new(),
            [Some(a), None],
            Some((d, e, 2)),
        ),
        (d, part, "title4", to(4), [None, Some(e)], None),
        (e, part, "title5", to(5), [Some(d), None], None),
        (
            web,
            root,
            "web",
            "/A << /S /URI /URI (x:y) >>".into(),
            [Some(one), Some(end)],
            None,
        ),
        (end, root, "title6", to(6), [Some(web), None], None),
    ];
    for (id, parent, title, target, [before, after], below) in items {
        let link = |key: &str, id: Option<u32>| {
            id.map_or_else(String::new, |id| format!("/{key} {id} 0 R "))
        };
        let below = below.map_or_else(String::new, |(first, last, count)| {
            format!("/First {first} 0 R /Last {last} 0 R /Count {count}")
        });
        let (before, after) = (link("Prev", before), link("Next", after));
        book.b.set(
            id,
            format!(
                "<< /Title ({title}) /Parent {parent} 0 R {target} {before} {after} {below} >>"
            ),
        );
    }
    book.b.set(
        root,
        format!("<< /First {one} 0 R /Last {end} 0 R /Count 7 >>"),
    );
    book.catalog = format!("/Outlines {root} 0 R");
    let file = book.finish(&[]);
    let whole = "title0>0+(title1>1(title2>2 title3>3) part>-+(title4>4 title5>5)) web>- title6>6";
    assert_eq!(outline(&file), whole);

    let changed = |sources: &[usize]| {
        let new = rewritten(&file, sources);
        assert_eq!(left(&new, "title"), left(&new, "content"));
        check_outline(&new);
        outline(&new)
    };
    assert_eq!(changed(&[0, 1, 2, 3, 4, 5, 6]), whole);
    // Those below it take its place, though it was closed.
    assert_eq!(
        changed(&[0, 2, 3, 4, 5, 6]),
        "title0>0+(title2>1 title3>2 part>-+(title4>3 title5>4)) web>- title6>5"
    );
    assert_eq!(
        changed(&[6, 1, 2, 3, 5]),
        "title1>1(title2>2 title3>3) part>-+(title5>4) web>- title6>0"
    );
    // What has only held others together goes with them.
    assert_eq!(changed(&[0, 1]), "title0>0+(title1>1) web>-");
    assert_eq!(changed(&[6]), "web>- title6>0");
}

/// Checks that the entries of the outline refer to each other in both directions.
fn check_outline(file: &Arc<[u8]>) {
    // hayro does not follow a reference back to where it has come from, so only the references
    // themselves are compared.
    fn check(pdf: &Pdf, parent: ObjRef) -> i64 {
        let get = |id: ObjRef| pdf.xref().get::<Dict<'_>>(id.into()).unwrap();
        let mut before = None;
        let mut next = get(parent).get_ref("First");
        let mut count = 0;
        while let Some(this) = next {
            let item = get(this);
            assert_eq!(item.get_ref("Parent"), Some(parent));
            assert_eq!(item.get_ref("Prev"), before);
            let shown = item.get::<i64>("Count").unwrap_or(0);
            assert_eq!(shown.abs(), check(pdf, this));
            count += 1 + shown.max(0);
            before = Some(this);
            next = item.get_ref("Next");
        }
        assert_eq!(get(parent).get_ref("Last"), before);
        count
    }
    let pdf = parse(file);
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
    let root = catalog.get::<Dict<'_>>("Outlines").unwrap();
    let id = catalog.get_ref("Outlines").unwrap();
    assert_eq!(root.get::<i64>("Count"), Some(check(&pdf, id)));
}

#[test]
fn fields_go_with_the_last_page_they_are_on() {
    let mut book = Book::new(3);
    let widget = |page: String, more: String| {
        format!("<< /Type /Annot /Subtype /Widget /Rect [10 10 90 20] /P {page} {more} >>")
    };
    let mut annotations: Vec<Vec<u32>> = vec![Vec::new(); 3];
    let mut fields = Vec::new();
    // One of its own for each page.
    for (i, all) in annotations.iter_mut().enumerate() {
        let more = format!("/FT /Tx /T (field{i}) /TU (help{i}) /V (value{i})");
        fields.push(book.b.add(widget(book.page(i), more)));
        all.push(fields[i]);
    }
    // One that is on pages 1 and 2, below a group that has another one on page 1.
    let [group, both, only] = [(); 3].map(|()| book.b.reserve());
    let kids: Vec<u32> = (1..3)
        .map(|i| {
            book.b
                .add(widget(book.page(i), format!("/Parent {both} 0 R")))
        })
        .collect();
    annotations[1].extend([kids[0], only]);
    annotations[2].push(kids[1]);
    book.b.set(
        group,
        format!("<< /T (group) /Kids [{both} 0 R {only} 0 R] >>"),
    );
    book.b.set(
        both,
        format!(
            "<< /T (both) /FT /Tx /V (shared) /Parent {group} 0 R /Kids [{} 0 R {} 0 R] >>",
            kids[0], kids[1]
        ),
    );
    let more = format!("/T (only1) /FT /Tx /V (lonely1) /Parent {group} 0 R");
    book.b.set(only, widget(book.page(1), more));
    // One that the form does not list, on pages 0 and 1.
    let loose = book.b.reserve();
    let kids: Vec<u32> = (0..2)
        .map(|i| {
            let more = format!("/Parent {loose} 0 R /TU (loose{i})");
            let id = book.b.add(widget(book.page(i), more));
            annotations[i].push(id);
            id
        })
        .collect();
    book.b.set(
        loose,
        format!(
            "<< /T (missing) /FT /Tx /Kids [{} 0 R {} 0 R] >>",
            kids[0], kids[1]
        ),
    );
    let data = book.b.add("<< /T (data) /FT /Tx /V (hidden) >>");
    let xfa = book.b.add_stream("<text>content0 content1 content2</text>");
    book.catalog = format!(
        "/AcroForm << /Fields [{} 0 R {} 0 R {} 0 R {group} 0 R {data} 0 R] /DA (/F 0 Tf) \
         /CO [{} 0 R {only} 0 R] /XFA {xfa} 0 R >>",
        fields[0], fields[1], fields[2], fields[0]
    );
    let annotations: Vec<&[u32]> = annotations.iter().map(Vec::as_slice).collect();
    let file = book.finish(&annotations);

    let new = rewritten(&file, &[2, 0]);
    for word in ["content", "field", "help", "value"] {
        assert_eq!(left(&new, word), [0, 2], "{word}");
    }
    assert_eq!((left(&new, "loose"), left(&new, "only")), (vec![0], vec![]));
    let all = everything(&new);
    assert!(
        ["group", "both", "shared", "data", "hidden"]
            .iter()
            .all(|word| all.contains(word))
    );
    assert!(!all.contains("lonely") && !all.contains("XFA"));
    let pdf = parse(&new);
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
    let form = catalog.get::<Dict<'_>>("AcroForm").unwrap();
    let count = |key: &str| form.get::<Array<'_>>(key).unwrap().raw_iter().count();
    assert_eq!((count("Fields"), count("CO")), (4, 1));

    // Without pages that have fields, only the one without a place is left. The group had no
    // other page.
    let new = rewritten(&file, &[0]);
    let all = everything(&new);
    assert!(!all.contains("group") && !all.contains("shared") && all.contains("hidden"));
    // Nothing happens to the form if all pages stay.
    let new = rewritten(&file, &[2, 1, 0]);
    assert!(everything(&new).contains("XFA"));
    assert_eq!(left(&new, "value"), [0, 1, 2]);
}

#[test]
fn a_form_without_fields_goes() {
    let mut book = Book::new(2);
    let page = book.page(1);
    let field = book.b.add(format!(
        "<< /Subtype /Widget /Rect [1 1 9 9] /P {page} /FT /Tx /T (field1) >>"
    ));
    book.catalog = format!("/AcroForm << /Fields [{field} 0 R] /DA (/F 0 Tf) >>");
    let new = rewritten(&book.finish(&[&[], &[field]]), &[0]);
    assert!(!everything(&new).contains("AcroForm"));
}

#[test]
fn the_structure_says_nothing_about_deleted_pages() {
    let mut book = Book::new(3);
    let ids: Vec<u32> = (0..11).map(|_| book.b.reserve()).collect();
    let [
        root,
        doc,
        p0,
        p1,
        long,
        inner,
        p2,
        figure,
        empty,
        link,
        lost,
    ] = ids[..]
    else {
        unreachable!();
    };
    let [zero, one, two] = [0, 1, 2].map(|page| book.page(page));
    let annotation = book
        .b
        .add(format!("<< {LINK} /Dest [{one} /Fit] /StructParent 9 >>"));
    let e = |kind: &str, parent: u32, more: &str| {
        format!("<< /Type /StructElem /S /{kind} /P {parent} 0 R {more} >>")
    };
    for (id, body) in [
        (
            doc,
            e(
                "Document",
                root,
                &format!(
                    "/T (all1) /K [{p0} 0 R {p1} 0 R {long} 0 R {p2} 0 R {empty} 0 R {link} 0 R]"
                ),
            ),
        ),
        (
            p0,
            e("H1", doc, &format!("/T (title0) /ID (id0) /Pg {zero} /K 0")),
        ),
        (
            p1,
            e(
                "H1",
                doc,
                &format!("/T (title1) /ID (id1) /Pg {one} /K [0 {figure} 0 R]"),
            ),
        ),
        // A paragraph that begins on page 1 and goes on on page 2.
        (
            long,
            e(
                "P",
                doc,
                &format!(
                    "/ActualText (long1) /Pg {one} /K [1 << /Type /MCR /Pg {two} /MCID 1 >> {inner} 0 R]"
                ),
            ),
        ),
        (
            inner,
            e("Span", long, &format!("/ActualText (kept2) /Pg {two} /K 2")),
        ),
        (
            p2,
            e(
                "P",
                doc,
                &format!("/ActualText (\u{fe}\u{ff}) /Pg {two} /K 0"),
            ),
        ),
        // Its page is that of the element above.
        (figure, e("Figure", p1, "/Alt (picture1) /K 3")),
        (empty, e("TD", doc, &format!("/Alt (cell1) /Pg {one}"))),
        (
            link,
            e(
                "Link",
                doc,
                &format!("/Alt (see1) /Pg {zero} /K [4 << /Type /OBJR /Obj {annotation} 0 R >>]"),
            ),
        ),
        // Only the table below knows this one.
        (
            lost,
            e("P", doc, &format!("/ActualText (orphan1) /Pg {one} /K 9")),
        ),
        (
            root,
            format!(
                "<< /Type /StructTreeRoot /K {doc} 0 R /RoleMap << /H9 /H1 >> \
             /IDTree << /Names [(id0) {p0} 0 R (id1) {p1} 0 R] >> \
             /ParentTree << /Nums [0 [{p0} 0 R] 1 [{p1} 0 R {long} 0 R null {figure} 0 R {lost} 0 R] \
             2 [{p2} 0 R {long} 0 R {inner} 0 R] 9 {link} 0 R] >> >>"
            ),
        ),
    ] {
        book.b.set(id, body);
    }
    for (i, entries) in book.entries.iter_mut().enumerate() {
        *entries = format!("/StructParents {i}");
    }
    book.catalog = format!("/StructTreeRoot {root} 0 R /MarkInfo << /Marked true >>");
    let file = book.finish(&[&[annotation]]);

    let new = rewritten(&file, &[2, 0]);
    let all = everything(&new);
    for word in [
        "content", "title", "all", "long", "picture", "cell", "see", "orphan", "id",
    ] {
        assert!(!all.contains(&format!("{word}1")), "{word}1");
    }
    assert!(
        ["title0", "kept2", "id0", "H9"]
            .iter()
            .all(|word| all.contains(word))
    );
    let pdf = parse(&new);
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
    let root = catalog.get::<Dict<'_>>("StructTreeRoot").unwrap();
    let parts = |dict: &Dict<'_>| match dict.get::<Object<'_>>("K") {
        Some(Object::Array(parts)) => parts.raw_iter().count(),
        Some(_) => 1,
        None => 0,
    };
    let doc = root
        .get::<Array<'_>>("K")
        .unwrap()
        .iter::<Dict<'_>>()
        .next()
        .unwrap();
    // The first heading, both paragraphs of page 2 and what is left of the link.
    let kinds = doc.get::<Array<'_>>("K").unwrap();
    let counts: Vec<usize> = kinds.iter::<Dict<'_>>().map(|part| parts(&part)).collect();
    assert_eq!(counts, [1, 2, 1, 1]);
    // Nothing on page 1, nothing left.
    let new = rewritten(&file, &[1]);
    let all = everything(&new);
    assert!(all.contains("title1") && all.contains("picture1") && !all.contains("title0"));
    assert!(!all.contains("kept2") && !all.contains("long1"));
    let new = rewritten(&file, &[2, 1, 0]);
    assert!(everything(&new).contains("long1"));
}

#[test]
fn a_structure_without_pages_goes() {
    let mut book = Book::new(2);
    let root = book.b.reserve();
    let page = book.page(1);
    let element = book
        .b
        .add(format!("<< /S /P /P {root} 0 R /Pg {page} /K [0 1] >>"));
    book.b.set(
        root,
        format!("<< /Type /StructTreeRoot /K [{element} 0 R] >>"),
    );
    book.catalog = format!("/StructTreeRoot {root} 0 R");
    let new = rewritten(&book.finish(&[]), &[0]);
    assert!(!everything(&new).contains("StructTreeRoot"));
}

#[test]
fn shared_resources_keep_only_what_is_used() {
    // How the pages share: all of the resources, only the list, or a list of the same objects.
    for form in 0..4 {
        let mut book = Book::new(3);
        let inner = book
            .b
            .add_stream_with("/Subtype /Form /BBox [0 0 9 9]", "(inner2) pop");
        let forms: Vec<u32> = (0..3)
            .map(|i| {
                // The one of page 2 draws another one, with the resources of the page.
                let more = if i == 2 { "/Inner Do" } else { "" };
                let content = format!("(form{i}) pop {more}");
                book.b
                    .add_stream_with("/Subtype /Form /BBox [0 0 9 9]", content)
            })
            .collect();
        let entries: String = (0..3).map(|i| format!("/X{i} {} 0 R ", forms[i])).collect();
        let entries = format!("<< {entries} /Inner {inner} 0 R >>");
        let list = book.b.add(entries.clone());
        let words: String = (0..3)
            .map(|i| format!("/W{i} << /ActualText (word{i}) >> "))
            .collect();
        let words = book.b.add(format!("<< {words} >>"));
        let font = "/Font << /F 2 0 R >>";
        let shared = book.b.add(format!(
            "<< {font} /XObject {entries} /Properties {words} 0 R >>"
        ));
        for (i, page) in book.entries.iter_mut().enumerate() {
            let resources = match form {
                0 => format!("{shared} 0 R"),
                1 => format!("<< {font} /XObject {list} 0 R /Properties {words} 0 R >>"),
                2 => format!("<< {font} /XObject {entries} /Properties {words} 0 R >>"),
                // A form on the page is what has them all.
                _ => format!("<< {font} /XObject << /Y {} 0 R >> >>", list + 3 + i as u32),
            };
            *page = format!("/Resources {resources}");
        }
        for i in 0..3 {
            // Only for the last way, but it does no harm.
            let entries = format!("/Subtype /Form /BBox [0 0 9 9] /Resources {shared} 0 R");
            let content = format!("/X{i} Do /Span /W{i} BDC EMC");
            assert_eq!(book.b.add_stream_with(&entries, content), list + 3 + i);
        }
        let contents = book.contents.clone();
        let draws = |i: usize| match form {
            3 => "/Y Do".to_string(),
            _ => format!("q /X{i} Do Q /Span /W{i} BDC EMC"),
        };
        let file = book.finish(&[]);
        // The content that the book has written is replaced by one that draws.
        let file = with_contents(&file, &contents, draws);
        assert_eq!(left(&file, "form"), [0, 1, 2]);
        for (sources, expected) in [(&[0, 2][..], &[0, 2][..]), (&[1], &[1]), (&[2], &[2])] {
            let new = rewritten(&file, sources);
            for word in ["form", "word"] {
                assert_eq!(
                    left(&new, word),
                    expected,
                    "{word}, way {form}, {sources:?}"
                );
            }
            let inner = left(&new, "inner");
            assert_eq!(!inner.is_empty(), sources.contains(&2), "way {form}");
        }
        assert_eq!(left(&rewritten(&file, &[2, 0, 1]), "form"), [0, 1, 2]);
    }
}

/// Appends other contents to a file, so that it has them instead.
fn with_contents(file: &Arc<[u8]>, ids: &[u32], content: impl Fn(usize) -> String) -> Arc<[u8]> {
    let mut out = file.to_vec();
    let text = String::from_utf8_lossy(file).into_owned();
    let before = text.rfind("startxref\n").unwrap() + 10;
    let before = text[before..].lines().next().unwrap().to_string();
    let trailer = &text[text.rfind("trailer\n<< ").unwrap() + 11..];
    let trailer = trailer.split(" >>\nstartxref").next().unwrap().to_string();
    let mut table = String::from("xref\n");
    for (i, id) in ids.iter().enumerate() {
        let content = content(i);
        table += &format!("{id} 1\n{:010} 00000 n \n", out.len());
        let length = content.len();
        out.extend(
            format!("{id} 0 obj\n<< /Length {length} >>\nstream\n{content}\nendstream\nendobj\n")
                .bytes(),
        );
    }
    let at = out.len();
    let end = format!("{table}trailer\n<< {trailer} /Prev {before} >>\nstartxref\n{at}\n%%EOF\n");
    out.extend(end.bytes());
    out.into()
}

#[test]
fn programs_leave_nothing_behind() {
    let mut book = Book::new(2);
    let xmp = "<x:xmpmeta><dc:title>kept0</dc:title><xmp:Thumbnails><rdf:li>picture1</rdf:li>\
               </xmp:Thumbnails></x:xmpmeta>";
    let metadata = book.b.add_stream_with("/Type /Metadata /Subtype /XML", xmp);
    let private = book.b.add_stream("private1");
    let piece = format!("/PieceInfo << /App << /Private {private} 0 R >> >>");
    let bead = book.b.reserve();
    let thread = book
        .b
        .add(format!("<< /F {bead} 0 R /I << /Title (thread1) >> >>"));
    book.b.set(
        bead,
        format!("<< /T {thread} 0 R /N {bead} 0 R /V {bead} 0 R >>"),
    );
    book.entries[0] = format!("{piece} /B [{bead} 0 R] /Tabs /S");
    book.catalog = format!("/Metadata {metadata} 0 R /Threads [{thread} 0 R] {piece}");
    let file = book.finish(&[]);
    let new = rewritten(&file, &[0]);
    let all = everything(&new);
    for word in ["picture1", "private1", "thread1", "PieceInfo", "content1"] {
        assert!(!all.contains(word), "{word}");
    }
    assert!(all.contains("kept0") && all.contains("Tabs"));
    let new = rewritten(&file, &[1, 0]);
    let all = everything(&new);
    assert!(
        ["picture1", "private1", "thread1"]
            .iter()
            .all(|word| all.contains(word))
    );
}

/// Returns the labels of a file with these ranges after its pages have been put into this order,
/// appended and rewritten.
fn labels(ranges: &str, count: usize, sources: &[usize]) -> Option<Vec<String>> {
    let mut book = Book::new(count);
    book.catalog = format!("/PageLabels << /Nums [{ranges}] >>");
    let file = book.finish(&[]);
    let new = text(&rewritten(&file, sources)).page_labels();
    let original = open(file);
    let appended = original.append(&order(sources)).unwrap();
    assert_eq!(text(&appended).page_labels(), new);
    new
}

#[test]
fn labels_stay_with_their_pages() {
    let book = "0 << /S /r >> 3 << /S /D >> 6 << /S /D /P (A-) /St 5 >> 8 << /P (Cover) >>";
    let labels = |sources: &[usize]| labels(book, 9, sources).unwrap();
    assert_eq!(
        labels(&[0, 1, 2, 3, 4, 5, 6, 7, 8]),
        ["i", "ii", "iii", "1", "2", "3", "A-5", "A-6", "Cover"]
    );
    assert_eq!(
        labels(&[8, 0, 2, 4, 5, 7]),
        ["Cover", "i", "iii", "2", "3", "A-6"]
    );
    assert_eq!(labels(&[7, 6, 5]), ["A-6", "A-5", "3"]);
}

#[test]
fn labels_that_only_count_go_on_counting() {
    for ranges in [
        "0 << /S /D >>",
        "0 << /S /D >> 2 << /S /D /St 3 >>",
        "3 << /S /D /St 4 >>",
    ] {
        assert_eq!(labels(ranges, 5, &[4, 0, 1]), None, "{ranges}");
    }
    // Pages before the first range have the numbers of their places.
    let labels = labels("1 << /S /D /P (x) >>", 3, &[1, 0, 2]).unwrap();
    assert_eq!(labels, ["x1", "1", "x2"]);
}

#[test]
fn moving_pages_keeps_everything() {
    // Nothing may get lost only because it goes through the same code.
    let file = linked();
    let words = |file: &Arc<[u8]>| -> BTreeSet<String> {
        let all = everything(file);
        let words = all.split(|c: char| !c.is_ascii_alphanumeric());
        // Without the numbers in the table of a file that is not packed.
        words
            .filter(|word| word.len() > 4 && !word.starts_with(|c: char| c.is_ascii_digit()))
            .map(Into::into)
            .collect()
    };
    let new = rewritten(&file, &[2, 0, 3, 1]);
    let missing: Vec<_> = words(&file).difference(&words(&new)).cloned().collect();
    assert_eq!(missing, ["trailer"]);
    let Some(Target::Dest(dest)) = text(&new).links(0).unwrap().pop().map(|link| link.target)
    else {
        panic!("no link");
    };
    assert_eq!((dest.page, dest.fit), (3, Fit::Xyz { zoom: None }));
}
