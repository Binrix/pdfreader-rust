//! Fills in forms, and checks what readers find and see afterwards.

mod common;

use std::sync::Arc;

use blatt_pdf::{
    Changes, EditError, Field, FieldId, FieldKind, FieldValue, Form, Original, Signature,
};
use blatt_testkit::form::{self, FONTS, place, sample};
use blatt_testkit::pdf;
use common::{SCALE, WHITE, at, draw, found, open, parse};
use hayro_syntax::object::dict::keys::{
    ACRO_FORM, ANNOTS, AP, AS, FIELDS, I, KIDS, N, PERMS, T, V,
};
use hayro_syntax::object::{Array, Dict, Name, Stream, String as PdfString};

const PAGE: &str = "/MediaBox [0 0 300 400]";
const WIDGET: &str = "/Type /Annot /Subtype /Widget /F 4";

fn text(text: &str) -> FieldValue {
    FieldValue::text(text)
}

fn options(chosen: &[u32]) -> FieldValue {
    FieldValue::Options {
        chosen: chosen.into(),
        top: 0,
    }
}

fn changes(original: &Original, values: &[(FieldId, FieldValue)]) -> Changes {
    Changes {
        fields: values.iter().cloned().collect(),
        draws_fields: true,
        ..Changes::none(original.page_count())
    }
}

/// Fills in a file in both ways, and checks the results.
fn filled(file: &Arc<[u8]>, values: &[(FieldId, FieldValue)]) -> [Arc<[u8]>; 2] {
    let original = open(file);
    let changes = changes(&original, values);
    let appended = original.append(&changes).unwrap();
    original.check(&changes, &appended).unwrap();
    [appended, original.rewrite(&changes).unwrap()]
}

fn form_of(file: &Arc<[u8]>) -> Arc<Form> {
    Arc::clone(open(file).form())
}

fn by_name<'f>(form: &'f Form, name: &str) -> &'f Field {
    let field = form.fields.iter().find(|field| &*field.name == name);
    field.unwrap_or_else(|| panic!("no field {name}"))
}

/// Returns whether anything but white paper is in this part of the first page.
fn is_marked(file: &Arc<[u8]>, [left, top, right, bottom]: [u32; 4]) -> bool {
    let tile = draw(file);
    let scale = u32::from(SCALE);
    let mut pixels = (top * scale..bottom * scale)
        .flat_map(|y| (left * scale..right * scale).map(move |x| (x, y)));
    pixels.any(|(x, y)| blatt_testkit::backend::pixel(&tile, x, y) != WHITE)
}

/// Returns the objects of the annotations on a page.
fn annotation<'a>(pdf: &'a hayro_syntax::Pdf, page: usize, nth: usize) -> Dict<'a> {
    let list = pdf.pages()[page].raw().get::<Array<'_>>(ANNOTS).unwrap();
    list.iter::<Dict<'_>>().nth(nth).unwrap()
}

#[test]
fn a_form_is_read_with_everything_that_people_need() {
    let form = form_of(&sample());
    let names: Vec<&str> = form.fields.iter().map(|field| &*field.name).collect();
    assert_eq!(
        names,
        [
            "name", "notes", "agree", "color", "country", "topics", "secret", "code", "locked",
            "city"
        ]
    );
    let field = |id: FieldId| form.field(id).unwrap();
    let name = field(place::NAME);
    assert_eq!(
        (&*name.label, &name.value),
        ("Full name", &text("Old Name"))
    );
    assert_eq!(name.widgets[0].area.bounds(), [50.0, 20.0, 250.0, 40.0]);
    assert!(name.is_open() && form.is_fillable() && !form.is_only_xfa() && !form.calculates);
    let locked = field(place::LOCKED);
    assert!(!locked.is_open() && locked.value == text("fixed"));

    let color = field(place::COLOR);
    assert_eq!(
        color.kind,
        FieldKind::Radio {
            can_be_empty: false
        }
    );
    let labels: Vec<&str> = color.widgets.iter().map(|widget| &*widget.label).collect();
    assert_eq!(labels, ["red", "green", "blue"]);
    let country = field(place::COUNTRY);
    let [first, _, third, _] = country.kind.options() else {
        panic!("four options");
    };
    assert_eq!((&*first.value, &*first.label), ("de", "Germany"));
    assert_eq!((&*third.value, &*third.label), ("Italy", "Italy"));
    assert_eq!(field(place::CITY).widgets[0].page, 1);
    assert_eq!(form.on_page(1), [(place::CITY, 0)]);
    assert_eq!(form.on_page(0).len(), 11);
    assert_eq!(form.pages_of(place::CITY), [1]);
    // A file without a form has nothing of all that.
    let none = form_of(&pdf::a4("", ""));
    assert!(none.fields.is_empty() && !none.is_fillable() && !none.is_only_xfa());
}

#[test]
fn what_is_filled_in_is_there_when_the_file_is_opened_again() {
    let values = [
        (place::NAME, text("Jürgen Müßig (jr.) \\ 50 €")),
        (place::NOTES, text("One line\nand another")),
        (place::AGREE, FieldValue::Button(Some(0))),
        (place::COLOR, FieldValue::Button(Some(1))),
        (place::COUNTRY, options(&[1])),
        (place::TOPICS, options(&[0, 2])),
        (place::CODE, text("AB12")),
        (place::CITY, text("Köln")),
    ];
    let file = sample();
    for new in filled(&file, &values) {
        let form = form_of(&new);
        for (id, value) in &values {
            assert_eq!(form.field(*id).unwrap().value, *value);
        }
        // Each of them is to be seen, and the others are as empty as before.
        for (top, is_filled) in [
            (20, true),
            (50, true),
            (160, true),
            (280, true),
            (250, false),
        ] {
            assert_eq!(
                is_marked(&new, [52, top + 2, 248, top + 18]),
                is_filled,
                "{top}"
            );
        }
        let pdf = parse(&new);
        let country = annotation(&pdf, 0, 6);
        assert_eq!(country.get::<PdfString<'_>>(V).unwrap().as_bytes(), b"fr");
        assert!(country.get::<Array<'_>>(I).unwrap().iter::<i32>().eq([1]));
        let topics = annotation(&pdf, 0, 7);
        assert_eq!(
            topics
                .get::<Array<'_>>(V)
                .unwrap()
                .iter::<PdfString<'_>>()
                .count(),
            2
        );
        let states: Vec<_> = (2..6)
            .map(|nth| {
                annotation(&pdf, 0, nth)
                    .get::<Name<'_>>(AS)
                    .unwrap()
                    .as_str()
                    .to_owned()
            })
            .collect();
        assert_eq!(states, ["Yes", "Off", "green", "Off"]);

        // Emptied, there is nothing left of them.
        let empty: Vec<_> = values
            .iter()
            .map(|(id, value)| match value {
                FieldValue::Text(_) => (*id, text("")),
                FieldValue::Button(_) if *id == place::AGREE => (*id, FieldValue::Button(None)),
                FieldValue::Options { .. } => (*id, options(&[])),
                _ => (*id, value.clone()),
            })
            .collect();
        for emptied in filled(&new, &empty) {
            let form = form_of(&emptied);
            assert!(form.field(place::NAME).unwrap().value.is_empty());
            assert!(!is_marked(&emptied, [52, 22, 248, 38]));
            assert!(!is_marked(&emptied, [52, 162, 248, 178]));
        }
    }
}

#[test]
fn nothing_is_left_of_an_old_value() {
    let widget = format!("{WIDGET} /Rect [50 340 250 360]");
    let old = form::picture(200, 20, "/Tx BMC q BT /Helv 12 Tf (Secret one) Tj ET Q EMC");
    let objects = [
        // With formatting, as a default, and as the private copy of another program.
        format!(
            "<< {widget} /FT /Tx /T (a) /V (Secret one) /RV (<p>Secret one</p>) /DV (Secret one) \
             /Contents (Secret one) \
             /XCopy (Secret one) /XList [1 << /Last (Secret one) >>] /XKept (guest) /M (D:20200101) /AP << /N @1 /D @1 >> /StructParent 0 >>"
        ),
        old,
        "<< /Type /StructTreeRoot /K @3 /ParentTree << /Nums [0 @3] >> >>".into(),
        "<< /Type /StructElem /S /Form /P @2 /Alt (Name: Secret one) /T (Name of the guest) \
          /K << /Type /OBJR /Obj @0 /Pg @P0 >> >>"
            .into(),
        form::stream("", "<xfa:data>Secret one</xfa:data>"),
    ];
    let file = form::file_with(
        &format!("{FONTS} /Fields [@0] /XFA @4"),
        &[(PAGE, &[0])],
        &objects,
        "/StructTreeRoot 5 0 R /NeedsRendering true",
    );
    assert_eq!(found(&file, &["Secret one", "guest"]).len(), 2);
    let original = open(&file);
    for value in ["Something new", ""] {
        let changes = changes(&original, &[(0, text(value))]);
        assert!(original.needs_rewrite(&changes));
        let new = original.rewrite(&changes).unwrap();
        assert_eq!(
            found(
                &new,
                &[
                    "Secret",
                    "XCopy",
                    "XList",
                    "D:2020",
                    "xfa",
                    "NeedsRendering"
                ]
            ),
            [""; 0]
        );
        // What the field is called stays, and so does what has nothing to do with the value.
        assert_eq!(found(&new, &["guest", "XKept"]), ["guest", "XKept"]);
        assert_eq!(form_of(&new).field(0).unwrap().value, text(value));
        assert!(!form_of(&new).has_xfa);
    }

    // Something that has been empty needs no new file, and its default stays.
    let empty = [format!("<< {widget} /FT /Tx /T (a) /DV (usual) >>")];
    let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &empty);
    let original = open(&file);
    let changes = changes(&original, &[(0, text("new"))]);
    assert!(!original.needs_rewrite(&changes));
    assert_eq!(
        found(&original.append(&changes).unwrap(), &["usual"]),
        ["usual"]
    );
}

/// Writes a file with one field to choose from, an element about it for screen readers, and
/// `entries`.
fn with_choice(entries: &str) -> Arc<[u8]> {
    let objects = [
        format!("<< {WIDGET} /Rect [50 300 250 360] /FT /Ch /T (a) /StructParent 0 {entries} >>"),
        "<< /Type /StructTreeRoot /K @2 /ParentTree << /Nums [0 @2] >> >>".into(),
        "<< /Type /StructElem /S /Form /P @1 /Alt (Animal: Zebra) /K << /Type /OBJR /Obj @0 \
          /Pg @P0 >> >>"
            .into(),
    ];
    form::file_with(
        &format!("{FONTS} /Fields [@0]"),
        &[(PAGE, &[0])],
        &objects,
        "/StructTreeRoot 4 0 R",
    )
}

#[test]
fn nothing_is_left_of_an_old_choice() {
    let all = "/Opt [[(z9) (Zebra)] [(l9) (Lion)] [(t9) (Tiger)]]";
    let copies = "/MyCopy (Zebra) /MyValue (z9) /MyName /z9 /MyList [1 << /Was (Zebra) >>] \
                  /MyOther (Tiger) /Contents (Zebra)";
    let (combo, list) = (1 << 17, 1 << 21);
    let more = "/MyJoined (Zebra, Tiger)";
    for (flags, value, new_value) in [
        (combo, "/V (z9) /DV (z9)", options(&[1])),
        (combo, "/V (Zebra) /DV (Zebra)", options(&[1])),
        (combo, "/V (z9) /DV (Zebra)", options(&[])),
        (list, "/V [(z9) (t9)] /I [0 2] /DV [(z9)]", options(&[1])),
    ] {
        let has_two = flags == list;
        let file = with_choice(&format!("/Ff {flags} {all} {value} {copies} {more}"));
        let original = open(&file);
        let changes = changes(&original, &[(0, new_value.clone())]);
        assert!(original.needs_rewrite(&changes), "{value}");
        let new = original.rewrite(&changes).unwrap();
        assert_eq!(found(&new, &["Animal"]), [""; 0], "{value}");
        let pdf = parse(&new);
        let widget = annotation(&pdf, 0, 0);
        for key in ["MyCopy", "MyValue", "MyName", "MyList", "DV", "Contents"] {
            assert!(!widget.contains_key(key.as_bytes()), "{key} of {value}");
        }
        // What has not been chosen can stay.
        for key in ["MyOther", "MyJoined"] {
            assert_eq!(widget.contains_key(key.as_bytes()), !has_two, "{value}");
        }
        // The option itself is still there.
        let form = form_of(&new);
        assert_eq!(form.field(0).unwrap().value, new_value);
        assert_eq!(&*form.field(0).unwrap().kind.options()[0].label, "Zebra");
    }
}

#[test]
fn what_nobody_understands_is_a_value_as_well() {
    for (entries, seen) in [
        // None of the options.
        ("/FT /Ch /Opt [(One) (Lion)] /V (Zebra)", options(&[])),
        ("/FT /Ch /Opt [(One) (Lion)] /V [(Zebra)]", options(&[])),
        (
            "/FT /Ch /Opt [(One) (Lion)] /V << /Was (Zebra) >>",
            options(&[]),
        ),
        (
            "/FT /Ch /Ff 131072 /Opt [(One)] /V [(Zebra)]",
            text("Zebra"),
        ),
        ("/FT /Tx /V [(Zebra)]", text("Zebra")),
        ("/FT /Tx /V [[(Zebra)]]", text("")),
        ("/FT /Tx /V << /Was (Zebra) >>", text("")),
        ("/FT /Tx /RV (Zebra)", text("")),
        ("/FT /Btn /V /Zebra /AS /Off", FieldValue::Button(None)),
    ] {
        let objects = [format!(
            "<< {WIDGET} /Rect [50 340 250 360] /T (a) {entries} /Copy (Zebra) >>"
        )];
        let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &objects);
        let original = open(&file);
        let field = original.form().field(0).unwrap().clone();
        assert_eq!(field.value, seen, "{entries}");
        let new = match field.kind {
            FieldKind::CheckBox => FieldValue::Button(Some(0)),
            FieldKind::List { .. } => options(&[1]),
            FieldKind::Combo { .. } => options(&[0]),
            _ => text("new"),
        };
        let changes = changes(&original, &[(0, new)]);
        assert!(original.needs_rewrite(&changes), "{entries}");
        let new = original.rewrite(&changes).unwrap();
        // Of values that are no text, nobody knows what a copy of them would look like.
        let is_read =
            !entries.contains("Was") && !entries.contains("[[") && !entries.contains("RV");
        let left: &[&str] = if is_read { &[] } else { &["Zebra"] };
        assert_eq!(found(&new, &["Zebra"]), left, "{entries}");
        assert_eq!(found(&new, &["Was"]), [""; 0], "{entries}");
    }
    // The same above the field, where others have it from as well.
    let objects = [
        "<< /T (group) /FT /Tx /RV (Zebra) /Kids [@1 @2] >>".to_owned(),
        format!("<< {WIDGET} /Rect [50 340 250 360] /T (a) /Parent @0 >>"),
        format!("<< {WIDGET} /Rect [50 300 250 320] /T (b) /Parent @0 >>"),
    ];
    let page = (PAGE, &[1, 2][..]);
    let file = form::file(&format!("{FONTS} /Fields [@0]"), &[page], &objects);
    let original = open(&file);
    for (values, left) in [
        (&[(0, text("new"))][..], &["Zebra"][..]),
        (&[(0, text("new")), (1, text("other"))], &[]),
    ] {
        let changes = changes(&original, values);
        assert!(original.needs_rewrite(&changes));
        let new = original.rewrite(&changes).unwrap();
        assert_eq!(found(&new, &["Zebra"]), left);
        let pdf = parse(&new);
        assert!(!annotation(&pdf, 0, 0).contains_key(b"RV"));
        let above = annotation(&pdf, 0, 0).get::<Dict<'_>>(b"Parent");
        assert!(!above.unwrap().contains_key(b"RV"));
        assert_eq!(
            annotation(&pdf, 0, 1).contains_key(b"RV"),
            values.len() == 1
        );
    }
    // An empty one is none.
    for entries in [
        "/FT /Tx /V ()",
        "/FT /Tx /V <FEFF>",
        "/FT /Tx /V null",
        "/FT /Ch /Opt [(One)] /V [] /I []",
        "/FT /Ch /Opt [(One)] /V [()]",
        "/FT /Btn /V /Off /AS /Off",
    ] {
        let objects = [format!(
            "<< {WIDGET} /Rect [50 340 250 360] /T (a) {entries} >>"
        )];
        let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &objects);
        let original = open(&file);
        let new = match original.form().field(0).unwrap().kind {
            FieldKind::CheckBox => FieldValue::Button(Some(0)),
            FieldKind::List { .. } => options(&[0]),
            _ => text("new"),
        };
        let changes = changes(&original, &[(0, new)]);
        assert!(!original.needs_rewrite(&changes), "{entries}");
    }
}

#[test]
fn the_color_of_text_needs_no_spaces() {
    let objects = [format!(
        "<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) /DA (0 0 1 rg/Helv 18 Tf) >>"
    )];
    let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &objects);
    for new in filled(&file, &[(0, text("IIIIII"))]) {
        let tile = draw(&new);
        let scale = u32::from(SCALE);
        let all =
            (42 * scale..58 * scale).flat_map(|y| (52 * scale..90 * scale).map(move |x| (x, y)));
        let mut pixels = all.map(|(x, y)| blatt_testkit::backend::pixel(&tile, x, y));
        assert!(pixels.any(|[red, _, blue, _]| red < 20 && blue > 240));
    }
}

#[test]
fn a_ticked_box_leaves_no_trace_either() {
    let on = form::picture(16, 16, "0 0 16 16 re f");
    let widget = format!("{WIDGET} /Rect [50 340 66 356]");
    let objects = [
        format!("<< {widget} /FT /Btn /T (a) /V /On /AS /On /AP << /N << /On @1 >> >> >>"),
        on,
    ];
    let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &objects);
    let original = open(&file);
    assert_eq!(
        original.form().field(0).unwrap().value,
        FieldValue::Button(Some(0))
    );
    let changes = changes(&original, &[(0, FieldValue::Button(None))]);
    assert!(original.needs_rewrite(&changes));
    let new = original.rewrite(&changes).unwrap();
    assert!(is_marked(&file, [50, 44, 66, 60]) && !is_marked(&new, [50, 44, 66, 60]));
    // The picture stays for the next one who ticks it.
    for again in filled(&new, &[(0, FieldValue::Button(Some(0)))]) {
        assert!(is_marked(&again, [50, 44, 66, 60]));
    }
}

#[test]
fn buttons_follow_their_rules() {
    let button = |x: u32, more: &str| {
        let right = x + 16;
        format!("<< {WIDGET} /Rect [{x} 340 {right} 356] {more} >>")
    };
    let named = |x, parent, state| {
        button(
            x,
            &format!("/Parent @{parent} /AS /Off /AP << /N << /{state} @9 >> >>"),
        )
    };
    let file = |flags: u32| {
        let objects = vec![
            format!(
                "<< /FT /Btn /T (r) /Ff {flags} /Opt [(One) (Two) (Three)] /Kids [@1 @2 @3] >>"
            ),
            named(50, 0, "a"),
            named(80, 0, "b"),
            named(110, 0, "a"),
            // Two boxes of one field: one for yes and one for no.
            "<< /FT /Btn /T (c) /Kids [@5 @6] >>".into(),
            named(140, 4, "Yes"),
            named(170, 4, "No"),
            "null".into(),
            "null".into(),
            form::picture(16, 16, "0 0 16 16 re f"),
        ];
        let fields = format!("{FONTS} /Fields [@0 @4]");
        form::file(&fields, &[(PAGE, &[1, 2, 3, 5, 6])], &objects)
    };
    let (radio, in_unison, can_be_empty) = (1 << 15, 1 << 25, 1 << 14);

    let form = form_of(&file(radio | can_be_empty));
    let field = form.field(0).unwrap();
    assert_eq!(
        field.kind,
        FieldKind::Radio {
            can_be_empty: false
        }
    );
    let labels: Vec<&str> = field.widgets.iter().map(|widget| &*widget.label).collect();
    assert_eq!(labels, ["One", "Two", "Three"]);
    let off = FieldValue::Button(None);
    let third = field.clicked(2, &off);
    assert_eq!(third, FieldValue::Button(Some(2)));
    // One is on, although another one has the same name, and it cannot be switched off.
    assert!(field.is_on(2, &third) && !field.is_on(0, &third));
    assert_eq!(field.clicked(2, &third), third);
    assert_eq!(field.clicked(1, &third), FieldValue::Button(Some(1)));

    let form = form_of(&file(radio | in_unison));
    let field = form.field(0).unwrap();
    let on = field.clicked(2, &off);
    assert!(field.is_on(0, &on) && field.is_on(2, &on) && !field.is_on(1, &on));
    assert_eq!(on, FieldValue::Button(Some(0)));
    assert_eq!(field.clicked(0, &on), off);

    let boxes = form.field(1).unwrap();
    assert_eq!(boxes.kind, FieldKind::CheckBox);
    let yes = boxes.clicked(0, &off);
    assert_eq!(boxes.clicked(1, &yes), FieldValue::Button(Some(1)));
    assert_eq!(boxes.clicked(0, &yes), off);

    for (flags, states) in [
        (radio, ["Off", "Off", "a"]),
        (radio | in_unison, ["a", "Off", "a"]),
    ] {
        let value = form_of(&file(flags)).field(0).unwrap().switched_on(2);
        for new in filled(&file(flags), &[(0, value.clone())]) {
            let pdf = parse(&new);
            let found = [0, 1, 2].map(|nth| {
                let state = annotation(&pdf, 0, nth).get::<Name<'_>>(AS).unwrap();
                state.as_str().to_owned()
            });
            assert_eq!(found, states);
            assert_eq!(form_of(&new).field(0).unwrap().value, value);
        }
    }
}

#[test]
fn buttons_without_pictures_get_some() {
    let widget = |x: u32, more: &str| {
        let right = x + 20;
        format!("<< {WIDGET} /Rect [{x} 340 {right} 360] /MK << /BC [0 0 1] >> {more} >>")
    };
    let objects = [
        widget(50, "/FT /Btn /T (box)"),
        "<< /FT /Btn /T (radio) /Ff 32768 /Kids [@2 @3] >>".into(),
        widget(80, "/Parent @1"),
        widget(110, "/Parent @1"),
        // Only the picture for the state that is never there.
        widget(
            140,
            "/FT /Btn /T (half) /AS /Off /AP << /N << /Off @5 >> >>",
        ),
        form::picture(20, 20, "0.5 g 0 0 20 20 re f"),
        // The file says that it is on, and has no picture of that.
        widget(
            170,
            "/FT /Btn /T (on) /V /Ja /AS /Ja /AP << /D << /Ja @5 >> >>",
        ),
    ];
    let form = format!("{FONTS} /Fields [@0 @1 @4 @6]");
    let file = form::file(&form, &[(PAGE, &[0, 2, 3, 4, 6])], &objects);
    let form = form_of(&file);
    assert_eq!(by_name(&form, "on").value, FieldValue::Button(Some(0)));
    assert!(!is_marked(&file, [50, 40, 130, 60]));
    let values = [
        (0, FieldValue::Button(Some(0))),
        (1, FieldValue::Button(Some(1))),
        (2, FieldValue::Button(Some(0))),
    ];
    for new in filled(&file, &values) {
        let form = form_of(&new);
        for (id, value) in &values {
            assert_eq!(form.field(*id).unwrap().value, *value);
        }
        let tile = draw(&new);
        let middle = [60, 90, 120, 150, 180].map(|x| at(&tile, x, 50) != WHITE);
        // Everything that is on has a sign, and the other button only its border.
        assert_eq!(middle, [true, false, true, true, true]);
        assert!(is_marked(&new, [80, 40, 100, 60]));
        for off in filled(&new, &[(0, FieldValue::Button(None))]) {
            assert_eq!(at(&draw(&off), 60, 50), WHITE);
            assert!(is_marked(&off, [50, 40, 70, 60]));
        }
    }
}

#[test]
fn fields_take_what_they_need_from_those_above_them() {
    let widget = |y: u32, more: &str| {
        let top = y + 20;
        format!("<< {WIDGET} /Rect [50 {y} 250 {top}] {more} >>")
    };
    let objects = [
        "<< /T (group) /FT /Tx /DA (/Helv 12 Tf 1 0 0 rg) /V (shared) /Q 2 /MaxLen 9 /Kids [@1 @2 @3] >>"
            .to_owned(),
        widget(340, "/Parent @0 /T (first)"),
        widget(310, "/Parent @0 /T (second)"),
        // A field of its own with two places, one on the second page.
        "<< /Parent @0 /T (third) /V (own) /Kids [@4 @5] >>".into(),
        widget(280, "/Parent @3"),
        widget(280, "/Parent @3"),
    ];
    let pages = [(PAGE, &[1, 2, 4][..]), (PAGE, &[5][..])];
    let file = form::file("/Fields [@0]", &pages, &objects);
    let form = form_of(&file);
    let first = by_name(&form, "group.first");
    assert_eq!(first.value, text("shared"));
    assert!(matches!(
        first.kind,
        FieldKind::Text {
            max_len: Some(9),
            ..
        }
    ));
    let third = by_name(&form, "group.third");
    assert_eq!((third.widgets.len(), &third.value), (2, &text("own")));
    assert_eq!(form.pages_of(2), [0, 1]);

    for new in filled(&file, &[(0, text("new"))]) {
        let form = form_of(&new);
        let values = ["first", "second", "third"]
            .map(|name| by_name(&form, &format!("group.{name}")).value.clone());
        // The others keep what they have had from above.
        assert_eq!(values, [text("new"), text("shared"), text("own")]);
        // Red, and at the right side.
        let tile = draw(&new);
        assert!(!is_marked(&new, [50, 42, 200, 58]) && is_marked(&new, [220, 42, 250, 58]));
        let scale = u32::from(SCALE);
        let pixels =
            (220 * scale..250 * scale).flat_map(|x| (42 * scale..58 * scale).map(move |y| (x, y)));
        let mut pixels = pixels.map(|(x, y)| blatt_testkit::backend::pixel(&tile, x, y));
        assert!(pixels.all(|[red, green, blue, _]| red == 255 && green == blue));
    }
    // Windows does not look for the kind of a field any farther.
    for new in filled(&file, &[(2, text("new"))]) {
        let pdf = parse(&new);
        let widget = annotation(&pdf, 0, 2).get::<Dict<'_>>(b"Parent").unwrap();
        assert_eq!(widget.get::<Name<'_>>(b"FT").unwrap().as_ref(), b"Tx");
    }
    // Once nobody has the shared value any more, it is gone.
    let original = open(&file);
    let all = changes(&original, &[(0, text("new")), (1, text("other"))]);
    let new = original.rewrite(&all).unwrap();
    assert_eq!(found(&new, &["shared", "own"]), ["own"]);
    // All places of a field show the same.
    for new in filled(&file, &[(2, text("both"))]) {
        let pdf = parse(&new);
        for (page, nth) in [(0, 2), (1, 0)] {
            let pictures = annotation(&pdf, page, nth).get::<Dict<'_>>(AP).unwrap();
            let picture = pictures.get::<Stream<'_>>(N).unwrap();
            let data = picture.decoded().unwrap();
            assert!(String::from_utf8_lossy(&data).contains("(both) Tj"));
        }
    }
}

#[test]
fn fields_are_found_wherever_the_file_has_them() {
    let widget = |y: u32, more: &str| {
        let top = y + 20;
        format!("<< {WIDGET} /Rect [50 {y} 250 {top}] {more} >>")
    };
    let objects = [
        // Listed, but on no page.
        widget(370, "/FT /Tx /T (nowhere) /V (x)"),
        // On the page, but not listed.
        widget(340, "/FT /Tx /T (loose)"),
        // The same with something above it.
        "<< /T (above) /FT /Tx /Kids [@3] >>".into(),
        widget(310, "/Parent @2 /T (below)"),
        // Two that go round in circles.
        "<< /T (a) /FT /Tx /Parent @5 /Kids [@5 @6] >>".into(),
        "<< /T (b) /Parent @4 /Kids [@4] >>".into(),
        widget(280, "/Parent @4 /T (c)"),
        // Its own parent.
        widget(250, "/Parent @7 /FT /Tx /T (self)"),
        // The same name twice is one field.
        widget(220, "/FT /Tx /T (twin) /V (same)"),
        widget(190, "/FT /Tx /T (twin) /V (same)"),
        // No field at all.
        widget(160, "/T (nothing)"),
    ];
    let form = format!("{FONTS} /Fields [@0 @4 @8 @9 @4]");
    let direct = widget(130, "/FT /Tx /T (inline)");
    let entries = format!("{PAGE} /Annots [@1 @3 @6 @7 @8 @9 @10 {direct}]");
    let file = form::file(&form, &[(&entries, &[])], &objects);
    let form = form_of(&file);
    let names: Vec<&str> = form.fields.iter().map(|field| &*field.name).collect();
    assert_eq!(
        names,
        ["loose", "above.below", "a.c", "self", "twin", "inline"]
    );
    assert_eq!(form.fields[4].widgets.len(), 2);

    let values: Vec<_> = (0..6)
        .map(|id| (id, text(&format!("value {id}"))))
        .collect();
    for new in filled(&file, &values) {
        let form = form_of(&new);
        assert_eq!(form.fields.len(), 6);
        for (id, value) in &values {
            assert_eq!(form.field(*id).unwrap().value, *value, "{id}");
        }
        // Other readers go by the list.
        let pdf = parse(&new);
        let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
        let fields = catalog.get::<Dict<'_>>(ACRO_FORM).unwrap();
        let fields = fields.get::<Array<'_>>(FIELDS).unwrap();
        let name = |field: Dict<'_>| {
            let name = field.get::<PdfString<'_>>(T).unwrap();
            String::from_utf8_lossy(name.as_bytes()).into_owned()
        };
        let mut listed: Vec<String> = fields.iter::<Dict<'_>>().map(name).collect();
        listed.sort();
        assert_eq!(
            listed,
            [
                "a", "a", "above", "inline", "loose", "nowhere", "self", "twin", "twin"
            ]
        );
        assert!(!form.fields.iter().any(|field| !field.is_open()));
    }

    // Without any form, a field on a page is one all the same.
    let alone = [widget(340, "/FT /Tx /T (alone)")];
    let file = form::file("", &[(PAGE, &[0])], &alone);
    for new in filled(&file, &[(0, text("here"))]) {
        let form = form_of(&new);
        assert_eq!(form.field(0).unwrap().value, text("here"));
        assert!(is_marked(&new, [52, 42, 248, 58]));
    }
}

#[test]
fn programs_need_not_draw_fields_themselves() {
    let widget = |y: u32, more: &str| {
        let top = y + 20;
        format!("<< {WIDGET} /Rect [50 {y} 250 {top}] {more} >>")
    };
    let objects = [
        widget(340, "/FT /Tx /T (none) /V (no picture)"),
        widget(310, "/FT /Tx /T (old) /V (right) /AP << /N @4 >>"),
        widget(280, "/FT /Tx /T (empty)"),
        widget(
            250,
            "/FT /Btn /Ff 65536 /T (push) /MK << /CA (Send) /BG [0.8] >>",
        ),
        form::picture(200, 20, "BT /Helv 12 Tf 2 6 Td (wrong) Tj ET"),
    ];
    let fields = "/Fields [@0 @1 @2 @3]";
    let file = |flag: &str| {
        let form = format!("{FONTS} {fields} {flag}");
        form::file(&form, &[(PAGE, &[0, 1, 2, 3])], &objects)
    };
    let plain = file("");
    let undrawn: Vec<_> = form_of(&plain).undrawn().collect();
    assert_eq!(undrawn, [0, 3]);
    // The flag says that no picture can be relied on.
    let asked = file("/NeedAppearances true");
    let undrawn: Vec<_> = form_of(&asked).undrawn().collect();
    assert_eq!(undrawn, [0, 1, 3]);

    for (file, words) in [(&plain, vec!["(wrong)"]), (&asked, vec!["(right) Tj"])] {
        for new in filled(file, &[]) {
            assert!(is_marked(&new, [52, 42, 248, 58]) && is_marked(&new, [52, 132, 248, 148]));
            assert!(!is_marked(&new, [52, 102, 248, 118]));
            assert!(found(&new, &words).len() == 1, "{words:?}");
            assert_eq!(form_of(&new).undrawn().count(), 0);
            let pdf = parse(&new);
            let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
            let form = catalog.get::<Dict<'_>>(ACRO_FORM).unwrap();
            assert!(!form.contains_key(b"NeedAppearances"));
        }
    }
    // Nobody has asked for it.
    let original = open(&asked);
    let none = Changes::none(1);
    assert_eq!(original.append(&none).unwrap(), asked);
}

#[test]
fn text_is_upright_on_pages_of_any_kind() {
    // Each of them is turned against its page, as programs do it.
    for (rotation, turn) in [(0, 0), (90, 90), (180, 180), (270, 270), (0, 90), (0, 270)] {
        let page = format!("/MediaBox [-20 10 280 410] /CropBox [0 40 260 390] /Rotate {rotation}");
        let (width, height) = if turn % 180 == 0 {
            (120, 30)
        } else {
            (30, 120)
        };
        let objects = [format!(
            "<< {WIDGET} /Rect [60 200 {} {}] /FT /Tx /T (a) /MK << /R {turn} /BG [0.9 1 0.9] >> >>",
            60 + width,
            200 + height
        )];
        let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(&page, &[0])], &objects);
        let form = form_of(&file);
        let widget = &form.field(0).unwrap().widgets[0];
        assert_eq!((widget.style.width, widget.style.height), (120.0, 30.0));
        let [left, top, right, bottom] = widget.area.bounds();
        // Where the first letter is, as a reader of the page sees it.
        let corner = widget.style.on_page(0.0, 30.0);
        assert_eq!(widget.style.in_box(corner), [0.0, 30.0]);
        for new in filled(&file, &[(0, text("iiiiii"))]) {
            let tile = draw(&new);
            let scale = f32::from(SCALE);
            let dark = (0..tile.height).flat_map(|y| (0..tile.width).map(move |x| (x, y)));
            let dark = dark.filter(|(x, y)| blatt_testkit::backend::pixel(&tile, *x, *y)[0] < 100);
            let dark: Vec<[f32; 2]> = dark
                .map(|(x, y)| [(x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale])
                .collect();
            assert!(!dark.is_empty(), "{rotation} {turn}");
            for [x, y] in &dark {
                assert!((left..right).contains(x) && (top..bottom).contains(y));
                // At the beginning of the box, and in the middle of its height.
                let [across, up] = widget.style.in_box([*x, *y]);
                assert!((2.0..22.0).contains(&across), "{across}, {rotation} {turn}");
                assert!((8.0..22.0).contains(&up), "{up}, {rotation} {turn}");
            }
        }
    }
}

#[test]
fn letters_are_where_the_layout_says() {
    let file = sample();
    let original = open(&file);
    let form = original.form();
    for (id, words) in [
        (place::NAME, "mill mill"),
        (place::NOTES, "mill\nill"),
        (place::CODE, "lll"),
    ] {
        let widget = &form.field(id).unwrap().widgets[0];
        let layout = form.layout(id, 0, words).unwrap();
        let new = original
            .append(&changes(&original, &[(id, text(words))]))
            .unwrap();
        let tile = draw(&new);
        for (at, _) in words.char_indices().filter(|(_, c)| *c == 'l') {
            let [x, bottom, _] = layout.caret(at);
            // The letter is a line in the middle of its width.
            let x = x + 0.222 / 2.0 * layout.size;
            let middle = widget.style.on_page(x, bottom + 0.45 * layout.size);
            let [x, y] = middle.map(|at| (at * f32::from(SCALE)) as u32);
            let around = [-1, 0, 1]
                .map(|dx| blatt_testkit::backend::pixel(&tile, x.saturating_add_signed(dx), y)[0]);
            assert!(
                around.iter().any(|dark| *dark < 128),
                "{id} {at}: {around:?}"
            );
        }
    }
}

#[test]
fn characters_come_from_the_font_that_has_them() {
    let objects = [
        format!("<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) /DA (/Mono 12 Tf 0 g) >>"),
        // It has no umlauts, because its codes stand for something else.
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding << /Type /Encoding \
          /BaseEncoding /WinAnsiEncoding /Differences [228 /eacute 246 /eacute 252 /eacute] >> >>"
            .into(),
    ];
    let form = "/DR << /Font << /Mono @1 >> >> /Fields [@0]";
    let file = form::file(form, &[(PAGE, &[0])], &objects);
    let original = open(&file);
    assert_eq!(
        original.form().unwritable(0, "für 5 € жж 漢\n"),
        ['ж', '漢']
    );
    // The second one has been added to the file, and looks the same.
    for (words, font) in [("plain", "F0"), ("für", "F1")] {
        let new = original
            .append(&changes(&original, &[(0, text(words))]))
            .unwrap();
        let pdf = parse(&new);
        let picture = annotation(&pdf, 0, 0).get::<Dict<'_>>(AP).unwrap();
        let picture = picture.get::<Stream<'_>>(N).unwrap();
        let resources = picture.dict().get::<Dict<'_>>(b"Resources").unwrap();
        let used = resources.get::<Dict<'_>>(b"Font").unwrap();
        let names: Vec<String> = used.keys().map(|key| key.as_str().to_owned()).collect();
        assert_eq!(names, [font]);
        let base = used.get::<Dict<'_>>(font).unwrap();
        assert_eq!(
            base.get::<Name<'_>>(b"BaseFont").unwrap().as_str(),
            "Courier"
        );
        assert!(is_marked(&new, [52, 42, 248, 58]));
        assert_eq!(form_of(&new).field(0).unwrap().value, text(words));
    }
}

/// A field that says “Łódł”, in a picture with a font of its own, as programs write it that know more
/// letters than the form does.
fn polish(has_font: bool) -> Arc<[u8]> {
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding \
                /Differences [1 /Lslash /oacute /d /lslash] >> >>";
    let content = "/Tx BMC q BT /Own 12 Tf 2 6 Td <01020304> Tj ET Q EMC";
    // Once as an object, and once only in there.
    let own = if has_font {
        format!("/Font << /Own {font} >>")
    } else {
        String::new()
    };
    let picture = form::stream(
        &format!("/Type /XObject /Subtype /Form /BBox [0 0 200 20] /Resources << {own} >>"),
        content,
    );
    let words = "<FEFF014100F300640142>";
    let objects = [
        format!("<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) /V {words} /AP << /N @1 >> >>"),
        picture,
        format!("<< {WIDGET} /Rect [50 300 250 320] /FT /Tx /T (b) >>"),
    ];
    form::file(
        &format!("{FONTS} /Fields [@0 @2]"),
        &[(PAGE, &[0, 2])],
        &objects,
    )
}

#[test]
fn letters_come_from_the_picture_if_the_form_does_not_have_them() {
    let file = polish(true);
    let form = form_of(&file);
    assert_eq!(form.field(0).unwrap().value, text("Łódł"));
    let original = open(&file);
    assert_eq!(original.form().unwritable(0, "Łódłx ж"), ['ж']);
    // The other one has nothing but what the form knows.
    assert_eq!(original.form().unwritable(1, "Łódł"), ['Ł', 'ł']);
    for new in filled(&file, &[(0, text("Łódł x"))]) {
        let form = form_of(&new);
        assert_eq!(form.field(0).unwrap().value, text("Łódł x"));
        // All of them can be seen, and the next one who changes the text has them as well.
        let all = open(&new);
        assert_eq!(all.form().unwritable(0, "Łódł"), [' '; 0]);
        for at in [0, 2, 4, 5] {
            assert!(letter_is_drawn(&new, "Łódł x", at), "{at}");
        }
        assert_eq!(filled(&new, &[(0, text("ódł"))]).len(), 2);
    }
    // It goes with the last letter that needs it.
    let changes = changes(&original, &[(0, text("Lodz"))]);
    let new = original.rewrite(&changes).unwrap();
    assert_eq!(found(&new, &["Lslash"]), [""; 0]);
}

/// Returns whether there is anything in the first field where a letter of its text is.
fn letter_is_drawn(file: &Arc<[u8]>, words: &str, at: usize) -> bool {
    let original = open(file);
    let form = original.form();
    let layout = form.layout(0, 0, words).unwrap();
    let after = words[at..].chars().next().unwrap().len_utf8();
    let [[left, bottom, _], [right, ..]] = [at, at + after].map(|at| layout.caret(at));
    let style = &form.field(0).unwrap().widgets[0].style;
    let (a, b) = (
        style.on_page(left, bottom + layout.size),
        style.on_page(right, bottom),
    );
    let tile = draw(file);
    let pixels =
        |from: f32, to: f32| (from * f32::from(SCALE)) as u32 + 1..(to * f32::from(SCALE)) as u32;
    let mut dark = pixels(a[1], b[1]).flat_map(|y| pixels(a[0], b[0]).map(move |x| (x, y)));
    dark.any(|(x, y)| blatt_testkit::backend::pixel(&tile, x, y)[0] < 128)
}

#[test]
fn boxes_stand_for_letters_that_no_font_has() {
    let file = polish(false);
    let original = open(&file);
    assert_eq!(original.form().unwritable(0, "Łódł x"), ['Ł', 'ł']);
    for new in filled(&file, &[(0, text("Łódł x")), (1, text("fine"))]) {
        // Nothing is missing in the value, and nothing in the picture without a sign.
        let form = form_of(&new);
        assert_eq!(form.field(0).unwrap().value, text("Łódł x"));
        assert_eq!(form.field(1).unwrap().value, text("fine"));
        for at in [0, 2, 4, 5, 8] {
            let is_drawn = letter_is_drawn(&new, "Łódł x", at);
            assert_eq!(is_drawn, at != 7, "{at}");
        }
    }
}

#[test]
fn programs_with_more_fonts_may_go_on_drawing_fields() {
    let objects = |picture: &str| {
        [
            format!("<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) /V <FEFF0416> {picture} >>"),
            format!("<< {WIDGET} /Rect [50 300 250 320] /FT /Tx /T (b) /V (fine) >>"),
            form::picture(200, 20, "/Tx BMC q BT /Helv 12 Tf (Old) Tj ET Q EMC"),
        ]
    };
    let entries = format!("{FONTS} /Fields [@0 @1] /NeedAppearances true");
    for picture in ["", "/AP << /N @2 >>"] {
        let file = form::file(&entries, &[(PAGE, &[0, 1])], &objects(picture));
        for new in filled(&file, &[(1, text("other"))]) {
            let pdf = parse(&new);
            let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
            let form = catalog.get::<Dict<'_>>(ACRO_FORM).unwrap();
            assert_eq!(form.get::<bool>(b"NeedAppearances"), Some(true));
            // A picture that is there says more than boxes.
            let shown = annotation(&pdf, 0, 0).get::<Dict<'_>>(AP).unwrap();
            let shown = shown.get::<Stream<'_>>(N).unwrap();
            let shown = String::from_utf8_lossy(&shown.decoded().unwrap()).into_owned();
            assert_eq!(shown.contains("(Old)"), !picture.is_empty());
            assert!(is_marked(&new, [52, 42, 248, 58]));
        }
    }
}

#[test]
fn a_text_that_is_too_long_can_be_shortened() {
    let objects = [
        format!("<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) /MaxLen 4 /V (abcdefgh) >>"),
        format!(
            "<< {WIDGET} /Rect [50 300 250 320] /FT /Tx /T (b) /MaxLen 4 /Ff 16777216 \
             /V (abcdefgh) /MK << /BC [0 0 1] >> >>"
        ),
    ];
    let file = form::file(
        &format!("{FONTS} /Fields [@0 @1]"),
        &[(PAGE, &[0, 1])],
        &objects,
    );
    let original = open(&file);
    for (words, is_right) in [
        ("abcdefg", true),
        ("bdfgh", true),
        ("abcdefgh", true),
        ("wxyz", true),
        ("", true),
        ("abcdefgx", false),
        ("hgfedcba", false),
    ] {
        for id in [0, 1] {
            let accepts = original.form().accepts(id, &text(words));
            assert_eq!(accepts, is_right, "{words}");
            if is_right {
                for new in filled(&file, &[(id, text(words))]) {
                    assert_eq!(form_of(&new).field(id).unwrap().value, text(words));
                }
            }
        }
    }
    // None of the letters are beside the cells.
    let layout = original.form().layout(1, 0, "abcdefg").unwrap();
    assert!(layout.is_overfull && layout.caret(7)[0] <= 200.0);
}

#[test]
fn nobody_can_change_a_text_that_is_only_read_in_part() {
    let long = "x".repeat(blatt_pdf::MAX_FIELD_TEXT + 1);
    for (words, is_open) in [(&long[1..], true), (&long[..], false)] {
        let objects = [format!(
            "<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) /V ({words}) >>"
        )];
        let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &objects);
        assert_eq!(form_of(&file).field(0).unwrap().is_open(), is_open);
    }
}

#[test]
fn values_have_to_fit_their_fields() {
    let file = sample();
    let original = open(&file);
    for (id, value) in [
        (place::LOCKED, text("x")),
        (place::NAME, FieldValue::Button(None)),
        (place::CODE, text("more than eight")),
        (place::COLOR, FieldValue::Button(Some(3))),
        (place::COUNTRY, options(&[4])),
        (place::COUNTRY, options(&[0, 1])),
        (place::COUNTRY, text("Atlantis")),
        (place::TOPICS, options(&[2, 1])),
        (99, text("x")),
    ] {
        let changes = changes(&original, &[(id, value.clone())]);
        for result in [original.append(&changes), original.rewrite(&changes)] {
            assert!(
                matches!(result, Err(EditError::InvalidChanges(_))),
                "{id} {value:?}"
            );
        }
    }
}

#[test]
fn passwords_are_never_written() {
    let file = sample();
    let original = open(&file);
    let mut changes = changes(&original, &[(place::SECRET, text("open sesame"))]);
    // While the file is open, somebody can see that there is something.
    for new in [
        original.append(&changes).unwrap(),
        original.rewrite(&changes).unwrap(),
    ] {
        assert_eq!(found(&new, &["sesame"]), [""; 0]);
        assert!(is_marked(&new, [52, 252, 248, 268]));
        assert!(form_of(&new).field(place::SECRET).unwrap().value.is_empty());
    }
    changes.forget_passwords(original.form());
    let new = original.append(&changes).unwrap();
    assert!(!is_marked(&new, [52, 252, 248, 268]));
}

#[test]
fn other_choices_can_be_written_where_the_form_lets_people() {
    let objects = [format!(
        "<< {WIDGET} /Rect [50 340 250 360] /FT /Ch /T (a) /Ff 393216 /Opt [(One) (Two)] /V (Three) >>"
    )];
    let file = form::file(&format!("{FONTS} /Fields [@0]"), &[(PAGE, &[0])], &objects);
    assert_eq!(form_of(&file).field(0).unwrap().value, text("Three"));
    for value in [text("Four"), options(&[1]), options(&[])] {
        for new in filled(&file, &[(0, value.clone())]) {
            assert_eq!(form_of(&new).field(0).unwrap().value, value);
        }
    }
}

#[test]
fn a_list_shows_the_selected_options() {
    let original_file = sample();
    let original = open(&original_file);
    let form = original.form();
    let rows = form.rows_of(place::TOPICS, 0).unwrap();
    assert_eq!((rows.whole(), rows.last_top()), (3, 3));
    assert_eq!(rows.scrolled(5, 0), 3);
    assert_eq!(rows.scrolled(1, 3), 1);
    let [_, bottom, _, top] = rows.area(1, 0);
    assert_eq!(rows.at((bottom + top) / 2.0, 0), Some(1));
    assert_eq!(rows.at(1000.0, 0), None);
    let style = &form.field(place::TOPICS).unwrap().widgets[0].style;
    for (nth, top) in [(1, 0), (4, 3)] {
        let value = FieldValue::Options {
            chosen: [nth].into(),
            top,
        };
        for new in filled(&original_file, &[(place::TOPICS, value.clone())]) {
            assert_eq!(form_of(&new).field(place::TOPICS).unwrap().value, value);
            let tile = draw(&new);
            let color = |row: u32| {
                let [_, bottom, right, _] = rows.area(row, top);
                let [x, y] = style.on_page(right - 5.0, bottom + 3.0);
                at(&tile, x as u32, y as u32)
            };
            assert_eq!(color(nth), [153, 193, 218, 255]);
            assert_eq!(color(top), WHITE);
        }
    }
}

#[test]
fn the_seal_of_adobe_goes_with_every_change() {
    let signature = "<< /Type /Sig /Filter /Adobe.PPKLite /Contents (seal) >>";
    let certificate = |level: &str| {
        format!(
            "<< /Type /Sig /Contents (x) /ByteRange [0 1 2 3] /Reference [<< /TransformMethod /DocMDP \
             /TransformParams << {level} >> >>] >>"
        )
    };
    let widget = format!("<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) >>");
    let file = |catalog: &str, level: &str| {
        let objects = [widget.clone(), signature.into(), certificate(level)];
        let form = format!("{FONTS} /Fields [@0]");
        form::file_with(&form, &[(PAGE, &[0])], &objects, catalog)
    };
    // The numbers of the objects, which begin after the page tree and the font.
    let sealed = file("/Perms << /UR3 4 0 R >>", "");
    let original = open(&sealed);
    assert_eq!(original.signature(), Signature::None);
    assert_eq!(original.append(&Changes::none(1)).unwrap(), sealed);
    let mut turned = Changes::none(1);
    turned.pages[0].quarter_turns = 1;
    for changes in [turned, changes(&original, &[(0, text("new"))])] {
        for new in [
            original.append(&changes).unwrap(),
            original.rewrite(&changes).unwrap(),
        ] {
            let pdf = parse(&new);
            let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
            assert!(!catalog.contains_key(PERMS));
        }
        assert_eq!(
            found(&original.rewrite(&changes).unwrap(), &["seal"]),
            [""; 0]
        );
    }

    // That of the author stays, and can allow to fill in the form.
    let both = file("/Perms << /UR3 4 0 R /DocMDP 5 0 R >>", "/P 2");
    let original = open(&both);
    assert_eq!(original.signature(), Signature::OpenForm);
    let new = original
        .append(&changes(&original, &[(0, text("new"))]))
        .unwrap();
    assert_eq!(open(&new).signature(), Signature::OpenForm);
    assert!(new.starts_with(&both));
    for (level, expected) in [
        ("/P 1", Signature::Signed),
        ("/P 3", Signature::OpenForm),
        // That is what the standard says if it is missing.
        ("", Signature::OpenForm),
    ] {
        let file = file("/Perms << /DocMDP 5 0 R >>", level);
        assert_eq!(open(&file).signature(), expected, "{level}");
    }
}

#[test]
fn signatures_can_lock_fields() {
    let widget = |y: u32, name: &str| {
        let top = y + 20;
        format!("<< {WIDGET} /Rect [50 {y} 250 {top}] /FT /Tx /T ({name}) >>")
    };
    let objects = [
        widget(340, "a"),
        widget(310, "b"),
        format!("<< {WIDGET} /Rect [50 280 250 300] /FT /Sig /T (s) /V @3 >>"),
        "<< /Type /Sig /Contents (x) /Reference [<< /TransformMethod /FieldMDP /TransformParams \
          << /Action /Include /Fields [(a)] >> >>] >>"
            .into(),
    ];
    let form = format!("{FONTS} /Fields [@0 @1 @2]");
    let file = form::file(&form, &[(PAGE, &[0, 1, 2])], &objects);
    let form = form_of(&file);
    assert!(!form.field(0).unwrap().is_open() && form.field(1).unwrap().is_open());
    assert_eq!(form.field(2).unwrap().kind, FieldKind::Signature);
    assert!(!form.field(2).unwrap().is_open());
    assert_eq!(open(&file).signature(), Signature::Signed);
}

#[test]
fn forms_that_only_programs_of_adobe_understand_are_told_apart() {
    let objects = [form::stream("", "<xdp/>")];
    let file = form::file("/Fields [] /XFA @0", &[(PAGE, &[])], &objects);
    assert!(form_of(&file).is_only_xfa());
    let widget = format!("<< {WIDGET} /Rect [50 340 250 360] /FT /Tx /T (a) >>");
    let objects = [form::stream("", "<xdp/>"), widget];
    let file = form::file("/Fields [@1] /XFA @0 /CO [@1]", &[(PAGE, &[1])], &objects);
    let form = form_of(&file);
    assert!(form.has_xfa && !form.is_only_xfa() && form.calculates);
}

#[test]
fn fields_go_and_come_with_their_pages() {
    let file = sample();
    let original = open(&file);
    let mut changes = changes(
        &original,
        &[
            (place::NAME, text("First page")),
            (place::CITY, text("Second page")),
        ],
    );
    // The pages change places.
    changes.pages.reverse();
    for new in [
        original.append(&changes).unwrap(),
        original.rewrite(&changes).unwrap(),
    ] {
        let form = form_of(&new);
        assert_eq!(by_name(&form, "city").widgets[0].page, 0);
        assert_eq!(by_name(&form, "name").value, text("First page"));
    }
    // One of them goes, with all that has been written there.
    changes.pages.remove(1);
    let new = original.rewrite(&changes).unwrap();
    assert_eq!(
        found(&new, &["First page", "Old Name", "Second page"]),
        ["Second page"]
    );
    let form = form_of(&new);
    assert_eq!(form.fields.len(), 1);
    assert_eq!(form.field(0).unwrap().value, text("Second page"));
}

#[test]
fn the_sheet_shows_the_same_as_the_changed_file() {
    let values = [
        (place::NAME, text("The quick brown fox")),
        (place::NOTES, text("jumps over\nthe lazy dog")),
        (place::COUNTRY, options(&[2])),
        (place::TOPICS, options(&[1, 2])),
        (place::CODE, text("12345678")),
    ];
    sheets_show_the_same(&sample(), &values);
    // With the font of the picture that was there, and with boxes.
    sheets_show_the_same(&polish(true), &[(0, text("Łódł and łódź"))]);
    sheets_show_the_same(&polish(false), &[(0, text("Łódł and łódź"))]);

    // A page that the user has turned is as wide as it is high now.
    let file = sample();
    let (original, new) = (open(&file), draw(&file));
    let sheet = original.sheet(place::NAME, 0, 1).unwrap();
    let turned = draw(&sheet.file(&text("x"), [0.0; 2]).unwrap());
    assert_eq!((turned.width, turned.height), (new.height, new.width));
}

fn sheets_show_the_same(file: &Arc<[u8]>, values: &[(FieldId, FieldValue)]) {
    let original = open(file);
    let new = draw(&original.append(&changes(&original, values)).unwrap());
    for (id, value) in values {
        let sheet = original.sheet(*id, 0, 0).unwrap();
        let alone = draw(&sheet.file(value, [0.0; 2]).unwrap());
        assert_eq!((alone.width, alone.height), (new.width, new.height));
        let bounds = original.form().field(*id).unwrap().widgets[0].area.bounds();
        let [left, top, right, bottom] = bounds.map(|side| side as u32 * u32::from(SCALE));
        let mut count = 0;
        for (x, y) in (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))) {
            let [a, b] = [&alone, &new].map(|tile| blatt_testkit::backend::pixel(tile, x, y));
            assert_eq!(a, b, "{id} ({x}, {y})");
            count += usize::from(a != WHITE);
        }
        assert!(count > 100);
    }
}

#[test]
fn a_field_can_be_left_out_of_the_picture() {
    let file = sample();
    let original = open(&file);
    let changes = Changes {
        hidden_fields: [place::NAME].into(),
        ..Changes::none(2)
    };
    let new = original.append(&changes).unwrap();
    assert!(is_marked(&file, [48, 18, 252, 42]) && !is_marked(&new, [48, 18, 252, 42]));
}

#[test]
fn the_kids_of_a_group_stay_where_they_are() {
    let file = sample();
    for new in filled(&file, &[(place::COLOR, FieldValue::Button(Some(2)))]) {
        let pdf = parse(&new);
        let parent = annotation(&pdf, 0, 3).get::<Dict<'_>>(b"Parent").unwrap();
        assert_eq!(parent.get::<Name<'_>>(V).unwrap().as_ref(), b"blue");
        let kids = parent.get::<Array<'_>>(KIDS).unwrap();
        // hayro does not go in circles, so they cannot be read from here.
        assert_eq!(kids.raw_iter().count(), 3);
    }
}
