//! A file with nothing but one field on an empty page, for the window to show while somebody fills
//! it in.
//!
//! It is quick to write and to draw, however large the opened file is. The page has the same size and
//! the field the same place and the same picture as in the changed file, so nothing moves once that
//! is there.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use hayro_syntax::object::dict::keys::{AP, N, RECT};
use hayro_syntax::object::{Object, ObjectIdentifier, Rect};

use super::write::{font_in_file, picture_entries};
use super::{FieldId, FieldValue, Form};
use crate::value::Value;
use crate::write::{self, Reference, References};
use crate::xref::{self, Place};
use crate::{EditError, Original, pages, protection};

/// Most bytes of fonts. A form with larger ones is drawn with the whole file.
const MOST: usize = 40_000_000;

/// Writes pictures of one widget of a field.
pub struct Sheet {
    form: Arc<Form>,
    field: FieldId,
    widget: usize,
    /// The beginning of the file, which has its fonts, and where its objects are.
    start: Vec<u8>,
    places: BTreeMap<u32, Place>,
    /// Its two fonts as the picture refers to them.
    fonts: [Vec<u8>; 2],
    /// What the page says about itself, and where the widget is on it.
    page: Vec<u8>,
    rect: Vec<u8>,
}

/// Gives numbers to the objects that the fonts consist of.
#[derive(Default)]
struct Copies {
    count: u32,
    places: HashMap<ObjectIdentifier, Reference>,
    todo: VecDeque<(ObjectIdentifier, Reference)>,
}

impl References for Copies {
    fn find(&mut self, id: ObjectIdentifier) -> Option<Reference> {
        if let Some(place) = self.places.get(&id) {
            return Some(*place);
        }
        self.count += 1;
        let new = Reference::first(self.count);
        self.places.insert(id, new);
        self.todo.push_back((id, new));
        Some(new)
    }

    fn is_encrypted(&self) -> bool {
        false
    }
}

impl Sheet {
    /// Prepares pictures of a widget of a field in the `original`, whose page the user has turned by
    /// so many `quarter_turns`.
    pub(crate) fn new(
        original: &Original,
        form: Arc<Form>,
        field: FieldId,
        widget: usize,
        quarter_turns: u8,
    ) -> Result<Self, EditError> {
        let missing = EditError::InvalidChanges("a field that does not exist");
        let found = form
            .field(field)
            .and_then(|field| field.widgets.get(widget));
        let (pdf, found) = (&original.pdf, found.ok_or(missing.clone())?);
        let page = pdf
            .pages()
            .get(found.page as usize)
            .ok_or(missing.clone())?;
        let annotations = super::tree::widgets_on(page).into_iter();
        let mut dicts = annotations.filter(|(index, _)| *index == found.index);
        let dict = dicts
            .next()
            .and_then(|(_, item)| item.dict)
            .ok_or(missing.clone())?;
        let rect = dict.get::<Rect>(RECT).ok_or(missing)?;
        let sides = |rect: Rect| {
            let mut out = Vec::new();
            let sides = [rect.x0, rect.y0, rect.x1, rect.y1];
            Value::Array(sides.into_iter().map(Value::Decimal).collect())
                .write(&mut out, &mut Copies::default());
            out
        };
        let turns = (pages::degrees(page) + 90 * i64::from(quarter_turns % 4)) % 360;
        let mut sheet = Self {
            start: b"%PDF-1.7\n".to_vec(),
            places: BTreeMap::new(),
            fonts: Default::default(),
            page: [
                b"/Type/Page/MediaBox",
                &sides(page.intersected_crop_box())[..],
                format!("/Rotate {turns}").as_bytes(),
            ]
            .concat(),
            rect: sides(rect),
            field,
            widget,
            form: Arc::clone(&form),
        };
        let mut copies = Copies::default();
        let style = &found.style;
        for (nth, font) in [style.font, style.fallback].into_iter().enumerate() {
            let Some(face) = form.faces.get(font) else {
                continue;
            };
            let value = face
                .dictionary()
                .or_else(|| font_in_file(pdf, &face.source));
            if let Some(value) = value {
                value.write(&mut sheet.fonts[nth], &mut copies);
            }
        }
        while let Some((id, new)) = copies.todo.pop_front() {
            let mut body = Vec::new();
            match pdf.xref().get::<Object<'_>>(id) {
                Some(Object::Stream(stream)) => {
                    let protection = original.protection.as_ref();
                    let (data, _) = protection::read(protection, &original.data, &stream)?;
                    write::entries(&mut body, stream.dict(), &[b"Length"], &mut copies);
                    sheet.add(new, |out| write::stream(out, &body, &data));
                }
                Some(object) => {
                    write::object(&mut body, &object, &mut copies);
                    sheet.add(new, |out| out.extend(body));
                }
                None => sheet.add(new, |out| out.extend(b"null")),
            }
            if sheet.start.len() > MOST {
                return Err(EditError::TooLarge);
            }
        }
        Ok(sheet)
    }

    /// Returns the place of the page in the opened file, and which of the widgets it is about.
    pub fn place(&self) -> (FieldId, usize) {
        (self.field, self.widget)
    }

    fn add(&mut self, reference: Reference, body: impl FnOnce(&mut Vec<u8>)) {
        let position = u32::try_from(self.start.len()).unwrap_or(u32::MAX);
        let generation = reference.generation;
        let place = Place::At {
            position,
            generation,
        };
        self.places.insert(reference.number, place);
        write::indirect(&mut self.start, reference, body);
    }

    /// Writes a file that shows the field with this value, and its text `moved` to the right and up
    /// by so much. Returns `None` if there is nothing to show.
    pub fn file(&self, value: &FieldValue, moved: [f32; 2]) -> Option<Arc<[u8]>> {
        let field = self.form.field(self.field)?;
        let drawing = self.form.drawing(field, self.widget, value, moved)?;
        let fonts = drawing.fonts.iter().zip(&self.fonts).enumerate();
        let fonts = fonts.filter(|(_, (used, _))| used.is_some());
        let fonts: Vec<_> = fonts
            .map(|(nth, (_, font))| (format!("F{nth}").into_bytes(), Value::Written(font.clone())))
            .collect();
        let style = &field.widgets.get(self.widget)?.style;

        let mut file = Self {
            form: Arc::clone(&self.form),
            places: self.places.clone(),
            fonts: Default::default(),
            page: Vec::new(),
            rect: Vec::new(),
            start: self.start.clone(),
            ..*self
        };
        let count = self.places.len() as u32;
        let [catalog, tree, page, widget, picture] =
            [1, 2, 3, 4, 5].map(|nth| Reference::first(count + nth));
        let mut entries = Vec::new();
        picture_entries(style, fonts).write_entries(&mut entries, &mut Copies::default());
        file.add(picture, |out| {
            write::stream(out, &entries, &drawing.content)
        });
        file.add(widget, |out| {
            out.extend(b"<</Type/Annot/Subtype/Widget/Rect");
            out.extend(&self.rect);
            let pictures = Value::Dict(vec![(N.to_vec(), Value::New(picture))]);
            write::name(out, AP);
            pictures.write(out, &mut Copies::default());
            out.extend(b">>");
        });
        file.add(page, |out| {
            out.extend(b"<<");
            out.extend(&self.page);
            out.extend(b"/Parent");
            write::reference(out, tree);
            out.extend(b"/Annots[");
            write::reference(out, widget);
            out.extend(b"]>>");
        });
        file.add(tree, |out| pages::write_tree(out, &[page]));
        file.add(catalog, |out| {
            out.extend(b"<</Type/Catalog/Pages");
            write::reference(out, tree);
            out.extend(b">>");
        });
        let mut root = b"/Root".to_vec();
        write::reference(&mut root, catalog);
        xref::write(&mut file.start, 0, None, file.places, count + 6, &root)?;
        Some(file.start.into())
    }
}
