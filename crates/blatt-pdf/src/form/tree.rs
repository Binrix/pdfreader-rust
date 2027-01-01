//! Reads the tree of fields and the widgets on the pages, and brings both together.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blatt_crypt::decode_text;
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{
    AA, ACRO_FORM, ANNOTS, AP, AS, BTN, CH, CO, DA, DR, F, FF, FIELDS, FONT, FT, I, KIDS, MAX_LEN,
    N, NEED_APPEARANCES, OPT, PARENT, Q, RESOURCES, RV, SIG, SUBTYPE, T, TI, TU, TX, V, WIDGET,
    XFA,
};
use hayro_syntax::object::{
    Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Stream, String as PdfString,
};
use hayro_syntax::page::Page;

use super::face::{self, Face, Source};
use super::style::{Align, Instructions, Style};
use super::{Choice, Field, FieldId, FieldKind, FieldValue, Form, MAX_FIELD_TEXT, Node, Widget};
use crate::changes::Quad;
use crate::existing::{Item, List, clean};
use crate::signed;

/// How deep fields can be nested. Deeper ones are damaged or made to do harm.
const MAX_DEPTH: usize = 64;
/// Most options that are read of a field.
const MAX_OPTIONS: usize = 10_000;
/// Longest name or label that is read, in characters.
const MAX_NAME: usize = 500;
/// Flags of annotations that nobody gets to see: `Hidden` and `NoView`.
const NOT_SHOWN: u32 = 1 << 1 | 1 << 5;
/// The flag of those whose content the user must not change: `LockedContents`. The one that is
/// called `Locked` is about their place and size, and says nothing about the value of a field.
const FIXED_CONTENT: u32 = 1 << 9;

/// Flags of fields, as the standard counts them from 1.
mod flag {
    pub const READ_ONLY: u32 = 1;
    pub const REQUIRED: u32 = 1 << 1;
    pub const MULTILINE: u32 = 1 << 12;
    pub const PASSWORD: u32 = 1 << 13;
    pub const NO_TOGGLE_TO_OFF: u32 = 1 << 14;
    pub const RADIO: u32 = 1 << 15;
    pub const PUSH_BUTTON: u32 = 1 << 16;
    pub const COMBO: u32 = 1 << 17;
    pub const EDIT: u32 = 1 << 18;
    pub const FILE_SELECT: u32 = 1 << 20;
    pub const MULTI_SELECT: u32 = 1 << 21;
    pub const DO_NOT_SCROLL: u32 = 1 << 23;
    pub const COMB: u32 = 1 << 24;
    pub const IN_UNISON: u32 = 1 << 25;
}

/// A dictionary of the tree, with the way to it.
#[derive(Clone)]
struct Branch<'a> {
    id: Option<ObjectIdentifier>,
    dict: Dict<'a>,
    /// Its place in [`Tree::branches`].
    parent: Option<usize>,
    /// Its place among the kids of the one above.
    nth: usize,
    is_loose: bool,
}

/// All that hangs in the tree of fields, and above widgets that are missing there.
struct Tree<'a> {
    pdf: &'a Pdf,
    branches: Vec<Branch<'a>>,
    by_id: HashMap<ObjectIdentifier, usize>,
}

impl<'a> Tree<'a> {
    fn of(pdf: &'a Pdf, form: Option<&Dict<'a>>) -> Self {
        let mut tree = Self {
            pdf,
            branches: Vec::new(),
            by_id: HashMap::new(),
        };
        let fields = form.and_then(|form| form.get::<Array<'_>>(FIELDS));
        let fields: Vec<_> = fields.iter().flat_map(Array::raw_iter).collect();
        let mut open: Vec<_> = vec![(fields, None, 0)];
        while let Some((kids, parent, depth)) = open.pop() {
            for (nth, kid) in kids.into_iter().enumerate() {
                let id = kid.as_obj_ref().map(ObjectIdentifier::from);
                let Some(dict) = tree.resolve(kid) else {
                    continue;
                };
                // Some go in circles, and some are there twice.
                let Some(place) = tree.add(id, dict.clone(), parent, nth, false) else {
                    continue;
                };
                if let Some(kids) = dict.get::<Array<'_>>(KIDS).filter(|_| depth < MAX_DEPTH) {
                    open.push((kids.raw_iter().collect(), Some(place), depth + 1));
                }
            }
        }
        tree
    }

    fn resolve(&self, value: MaybeRef<Object<'a>>) -> Option<Dict<'a>> {
        match value {
            MaybeRef::Ref(id) => self.pdf.xref().get::<Object<'_>>(id.into())?.into_dict(),
            MaybeRef::NotRef(object) => object.into_dict(),
        }
    }

    fn add(
        &mut self,
        id: Option<ObjectIdentifier>,
        dict: Dict<'a>,
        parent: Option<usize>,
        nth: usize,
        is_loose: bool,
    ) -> Option<usize> {
        let place = self.branches.len();
        if let Some(id) = id {
            if self.by_id.contains_key(&id) {
                return None;
            }
            self.by_id.insert(id, place);
        }
        self.branches.push(Branch {
            id,
            dict,
            parent,
            nth,
            is_loose,
        });
        Some(place)
    }

    /// Returns the place of a widget on a page. If the tree does not have it, it is added together
    /// with what it says is above it.
    fn place_of(&mut self, id: Option<ObjectIdentifier>, dict: &Dict<'a>) -> usize {
        if let Some(place) = id.and_then(|id| self.by_id.get(&id)) {
            return *place;
        }
        let mut way = vec![(id, dict.clone())];
        let mut seen: HashSet<_> = id.into_iter().collect();
        let mut above = None;
        while let Some(next) = way.last().and_then(|(_, dict)| dict.get_ref(PARENT)) {
            let next = ObjectIdentifier::from(next);
            above = self.by_id.get(&next).copied();
            if above.is_some() || way.len() == MAX_DEPTH || !seen.insert(next) {
                break;
            }
            let Some(Object::Dict(dict)) = self.pdf.xref().get::<Object<'_>>(next) else {
                break;
            };
            way.push((Some(next), dict));
        }
        let mut place = self.branches.len();
        for (id, dict) in way.into_iter().rev() {
            let is_loose = above.is_none_or(|above: usize| self.branches[above].is_loose);
            let nth = above.map_or(0, |above| self.place_among_kids(above, id));
            place = self.add(id, dict, above, nth, is_loose).unwrap_or(place);
            above = Some(place);
        }
        place
    }

    fn place_among_kids(&self, parent: usize, id: Option<ObjectIdentifier>) -> usize {
        let kids = self.branches[parent].dict.get::<Array<'_>>(KIDS);
        let mut kids = kids.iter().flat_map(Array::raw_iter);
        let is_it = |kid: MaybeRef<Object<'_>>| kid.as_obj_ref().map(Into::into) == id;
        kids.position(is_it).unwrap_or(0)
    }

    /// Returns a place and all those above it.
    fn up(&self, place: usize) -> impl Iterator<Item = usize> {
        // Every parent has been added before its kids, so there are no circles.
        std::iter::successors(Some(place), |place| self.branches[*place].parent)
    }

    /// Returns the field that a widget is a part of: the closest one with a name.
    fn field_of(&self, place: usize) -> usize {
        let named = |place: &usize| self.branches[*place].dict.contains_key(T);
        let top = self.up(place).last().unwrap_or(place);
        self.up(place).find(named).unwrap_or(top)
    }

    /// Returns an entry that fields can take from those above them.
    fn inherited<T>(&self, place: usize, get: impl Fn(&Dict<'a>) -> Option<T>) -> Option<T> {
        self.up(place)
            .find_map(|place| get(&self.branches[place].dict))
    }
}

/// Reads the form of a file, together with its fonts if somebody wants to draw fields.
pub fn read(pdf: &Pdf, with_faces: bool) -> Form {
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id());
    let catalog = catalog.unwrap_or_default();
    let dict = catalog.get::<Dict<'_>>(ACRO_FORM);
    let mut tree = Tree::of(pdf, dict.as_ref());
    let mut widgets: Vec<(usize, u32, usize, Item<'_>)> = Vec::new();
    for (page, nr) in pdf.pages().iter().zip(0..) {
        for (index, item) in List::of(page).0.into_iter().enumerate() {
            let Some(dict) = item.dict.as_ref().filter(|dict| is_widget(dict)) else {
                continue;
            };
            let place = tree.place_of(item.id, dict);
            widgets.push((place, nr, index, item));
        }
    }
    let Some(dict) = dict.or_else(|| (!widgets.is_empty()).then(Dict::default)) else {
        return Form::default();
    };
    let mut reader = Reader {
        pdf,
        form: dict,
        fonts: Fonts::default(),
        locks: signed::locks(pdf),
        needs_pictures: false,
    };
    reader.needs_pictures = reader.form.get::<bool>(NEED_APPEARANCES) == Some(true);
    let (fields, order) = reader.fields(&tree, &widgets);
    let faces = match with_faces {
        true => reader.fonts.read(),
        false => Vec::new(),
    };
    Form {
        has_xfa: reader.form.contains_key(XFA),
        calculates: reader.calculates(&tree),
        needs_pictures: reader.needs_pictures,
        fields,
        order,
        faces,
    }
}

fn is_widget(dict: &Dict<'_>) -> bool {
    dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(WIDGET)
}

/// Returns whether a dictionary says what is in a field, whether somebody can make sense of it or
/// not.
fn has_value(dict: &Dict<'_>) -> bool {
    fn is_said(value: &Object<'_>, depth: usize) -> bool {
        match value {
            Object::Null(_) => false,
            // Some programs write an empty text as a mark for its encoding alone.
            Object::String(text) => !decode_text(text.as_bytes()).is_empty(),
            // That is what buttons have that are switched off.
            Object::Name(name) => !matches!(name.as_ref(), b"" | b"Off"),
            Object::Array(all) => {
                depth < MAX_DEPTH && {
                    let mut all = all.filter_iter::<Object<'_>>();
                    all.any(|value| is_said(&value, depth + 1))
                }
            }
            Object::Dict(dict) => dict.entries().next().is_some(),
            Object::Stream(stream) => stream.decoded().map_or(true, |data| !data.is_empty()),
            Object::Boolean(_) | Object::Number(_) => true,
        }
    }
    let marked = dict.get::<Array<'_>>(I);
    dict.contains_key(RV)
        || marked.is_some_and(|marked| marked.raw_iter().next().is_some())
        || dict
            .get::<Object<'_>>(V)
            .is_some_and(|value| is_said(&value, 0))
}

/// The fonts of the form by where they are, each of them once.
#[derive(Default)]
struct Fonts<'a> {
    found: Vec<FoundFont<'a>>,
}

struct FoundFont<'a> {
    source: Source,
    dict: Option<Dict<'a>>,
    /// Whether only pictures in the file are written with it.
    is_spare: bool,
}

impl<'a> Fonts<'a> {
    fn add(&mut self, source: Source, dict: Option<Dict<'a>>) -> usize {
        self.add_as(source, dict, false)
    }

    fn add_as(&mut self, source: Source, dict: Option<Dict<'a>>, is_spare: bool) -> usize {
        let known = self.found.iter().position(|other| other.source == source);
        if let Some(known) = known {
            self.found[known].is_spare &= is_spare;
            return known;
        }
        self.found.push(FoundFont {
            source,
            dict,
            is_spare,
        });
        self.found.len() - 1
    }

    /// Reads all of them. One that cannot be used is replaced by a similar one.
    fn read(&self) -> Vec<Face> {
        let reader = face::Reader::new();
        let faces = self.found.iter().map(|font| {
            if let Source::Standard(nth) = font.source {
                return reader.standard(nth);
            }
            // One that has next to nothing is there for a few words of the form itself. But a
            // picture can have a font for a single character that all others lack.
            let least = if font.is_spare { 1 } else { 2 };
            let dict = font.dict.as_ref();
            let face = dict.and_then(|dict| reader.read(dict, font.source.clone(), least));
            face.unwrap_or_else(|| {
                if font.is_spare {
                    return Face::empty(font.source.clone());
                }
                let name = dict.and_then(|dict| dict.get::<Name<'_>>(b"BaseFont"));
                let name = name.map_or_else(Vec::new, |name| name.as_ref().to_vec());
                reader.standard(face::standard_like(&name))
            })
        });
        faces.collect()
    }
}

struct Reader<'a> {
    pdf: &'a Pdf,
    form: Dict<'a>,
    fonts: Fonts<'a>,
    /// What signatures do not let anybody change.
    locks: signed::Locks,
    needs_pictures: bool,
}

type Order = HashMap<u32, Vec<(FieldId, u32)>>;

impl<'a> Reader<'a> {
    fn fields(
        &mut self,
        tree: &Tree<'a>,
        widgets: &[(usize, u32, usize, Item<'a>)],
    ) -> (Vec<Field>, Order) {
        let mut fields: Vec<Field> = Vec::new();
        let mut places: HashMap<usize, usize> = HashMap::new();
        let mut names: HashMap<(Arc<str>, Vec<u8>), usize> = HashMap::new();
        for (place, page, index, item) in widgets {
            let node = tree.field_of(*place);
            let Some(dict) = &item.dict else { continue };
            let known = places.get(&node).copied();
            let field = match known {
                Some(field) => field,
                None => {
                    let kind = tree.inherited(*place, |dict| dict.get::<Name<'_>>(FT));
                    let Some(kind) = kind else { continue };
                    let name = self.name(tree, node);
                    let key = (Arc::clone(&name), kind.as_ref().to_vec());
                    let same = names.get(&key).copied().filter(|_| !name.is_empty());
                    let node_of = self.node(tree, node);
                    let field = match same {
                        Some(field) => field,
                        None => {
                            let Some(field) = self.field(tree, *place, node, name) else {
                                continue;
                            };
                            fields.push(field);
                            names.insert(key, fields.len() - 1);
                            fields.len() - 1
                        }
                    };
                    match node_of {
                        Some(node) => fields[field].nodes.push(node),
                        // Nobody could write it back to where it is.
                        None if item.id.is_some() => fields[field].is_locked = true,
                        None => {}
                    }
                    places.insert(node, field);
                    field
                }
            };
            let Some(page_of) = self.pdf.pages().get(*page as usize) else {
                continue;
            };
            let widget = self.widget(tree, *place, dict, page_of, &fields[field], *page, *index);
            if let Some(widget) = widget {
                let flags = dict.get::<u32>(F).unwrap_or(0);
                let field = &mut fields[field];
                field.is_locked |= flags & FIXED_CONTENT != 0;
                let mut way = tree.up(*place).map(|up| &tree.branches[up].dict);
                field.had_value |= way.any(has_value);
                let between = tree.up(*place).take_while(|up| *up != node).skip(1);
                let between = between.filter_map(|up| tree.branches[up].id).collect();
                field.widgets.push(Widget {
                    id: item.id,
                    between,
                    ..widget
                });
            }
        }
        let dicts: HashMap<(u32, usize), &Dict<'a>> = widgets
            .iter()
            .filter_map(|(_, page, index, item)| Some(((*page, *index), item.dict.as_ref()?)))
            .collect();
        for field in &mut fields {
            number_states(field);
            self.finish(field, &dicts);
            field.spare = self.spare_fonts(field, &dicts);
        }
        let order = self.order(&fields);
        (fields, order)
    }

    fn node(&self, tree: &Tree<'a>, place: usize) -> Option<Node> {
        let ids: Option<Vec<_>> = tree.up(place).map(|up| tree.branches[up].id).collect();
        let ids = ids?;
        Some(Node {
            id: ids[0],
            above: ids[1..].to_vec(),
            is_loose: tree.branches[place].is_loose,
        })
    }

    /// Returns the names of a field and of all above it, with dots between them.
    fn name(&self, tree: &Tree<'a>, place: usize) -> Arc<str> {
        let parts = tree
            .up(place)
            .filter_map(|up| text(&tree.branches[up].dict, T, MAX_NAME));
        let mut parts: Vec<String> = parts.collect();
        parts.reverse();
        parts.join(".").into()
    }

    /// Reads the field at `node`, of which the one at `place` is a widget. Widgets and value come
    /// later.
    fn field(&self, tree: &Tree<'a>, place: usize, node: usize, name: Arc<str>) -> Option<Field> {
        let flags = tree.inherited(place, |dict| dict.get::<u32>(FF));
        let flags = flags.unwrap_or(0);
        let has = |flag: u32| flags & flag != 0;
        let options = || -> Arc<[Choice]> {
            let options = tree.inherited(place, |dict| dict.get::<Array<'_>>(OPT));
            let options = options.iter().flat_map(Array::filter_iter::<Object<'_>>);
            options.take(MAX_OPTIONS).filter_map(choice).collect()
        };
        let kind = tree.inherited(place, |dict| dict.get::<Name<'_>>(FT))?;
        let kind = match kind.as_ref() {
            TX => {
                let max_len = tree.inherited(place, |dict| dict.get::<u32>(MAX_LEN));
                let is_multiline = has(flag::MULTILINE);
                let is_password = has(flag::PASSWORD);
                let is_plain = !is_multiline && !is_password && !has(flag::FILE_SELECT);
                FieldKind::Text {
                    is_multiline,
                    is_password,
                    max_len,
                    is_comb: has(flag::COMB) && is_plain && max_len.is_some_and(|len| len > 0),
                    scrolls: !has(flag::DO_NOT_SCROLL),
                }
            }
            BTN if has(flag::PUSH_BUTTON) => FieldKind::PushButton,
            BTN if has(flag::RADIO) => FieldKind::Radio {
                can_be_empty: !has(flag::NO_TOGGLE_TO_OFF),
            },
            BTN => FieldKind::CheckBox,
            CH if has(flag::COMBO) => FieldKind::Combo {
                options: options(),
                is_editable: has(flag::EDIT),
            },
            CH => FieldKind::List {
                options: options(),
                is_multiple: has(flag::MULTI_SELECT),
            },
            SIG => FieldKind::Signature,
            _ => return None,
        };
        let value = tree.inherited(place, |dict| {
            dict.get::<Object<'_>>(V)
                .filter(|value| !matches!(value, Object::Null(_)))
        });
        let dict = &tree.branches[node].dict;
        let indices = tree.inherited(place, |dict| dict.get::<Array<'_>>(I));
        let top = tree.inherited(place, |dict| dict.get::<u32>(TI));
        let mut value = read_value(&kind, value, indices.as_ref(), top.unwrap_or(0));
        let mut is_too_long = false;
        if let FieldValue::Text(text) = &value
            && let Some((end, _)) = text.char_indices().nth(MAX_FIELD_TEXT)
        {
            // The rest would be lost with any change.
            is_too_long = true;
            value = FieldValue::text(&text[..end]);
        }
        let label = text(dict, TU, MAX_NAME).or_else(|| text(dict, T, MAX_NAME));
        Some(Field {
            label: label.unwrap_or_default().into(),
            had_value: false,
            is_locked: has(flag::READ_ONLY) || self.locks.contains(&name) || is_too_long,
            is_required: has(flag::REQUIRED),
            // For boxes, that has always been so.
            is_in_unison: matches!(kind, FieldKind::CheckBox) || has(flag::IN_UNISON),
            is_undrawn: false,
            has_drawn_text: false,
            spare: Vec::new(),
            name,
            kind,
            value,
            widgets: Vec::new(),
            nodes: Vec::new(),
        })
    }

    #[expect(clippy::too_many_arguments, reason = "all of it is about one widget")]
    fn widget(
        &mut self,
        tree: &Tree<'a>,
        place: usize,
        dict: &Dict<'a>,
        page_of: &Page<'a>,
        field: &Field,
        page: u32,
        index: usize,
    ) -> Option<Widget> {
        let instructions = tree.inherited(place, |dict| dict.get::<PdfString<'_>>(DA));
        let instructions = instructions.or_else(|| self.form.get::<PdfString<'_>>(DA));
        let instructions = instructions.map_or_else(Vec::new, |text| text.as_bytes().to_vec());
        let instructions = Instructions::read(&instructions);
        let align = tree.inherited(place, |dict| dict.get::<u32>(Q));
        let align = match align.or_else(|| self.form.get::<u32>(Q)) {
            Some(1) => Align::Center,
            Some(2) => Align::Right,
            _ => Align::Left,
        };
        let mut style = Style::read(dict, page_of, &instructions, align)?;
        (style.font, style.fallback) = match field.kind {
            FieldKind::CheckBox | FieldKind::Radio { .. } => {
                let signs = self.fonts.add(Source::Standard(face::signs()), None);
                (signs, signs)
            }
            FieldKind::Signature => (0, 0),
            _ => self.font(dict, &instructions.font),
        };
        let flags = dict.get::<u32>(F).unwrap_or(0);
        let corners = [0.0, style.width]
            .into_iter()
            .flat_map(|x| [0.0, style.height].map(|y| style.on_page(x, y)));
        let corners: Vec<[f32; 2]> = corners.collect();
        let side = |i: usize, pick: fn(f32, f32) -> f32| {
            corners
                .iter()
                .map(|corner| corner[i])
                .reduce(pick)
                .unwrap_or(0.0)
        };
        let area = Quad::upright(
            side(0, f32::min),
            side(1, f32::min),
            side(0, f32::max),
            side(1, f32::max),
        );
        let (state, label) = match field.kind {
            FieldKind::CheckBox | FieldKind::Radio { .. } => {
                let nth = tree.branches[place].nth;
                let options = tree.inherited(place, |dict| dict.get::<Array<'_>>(OPT));
                let option =
                    options.and_then(|options| options.filter_iter::<Object<'_>>().nth(nth));
                let option = option.and_then(choice).map(|choice| choice.label);
                let state = state_name(dict);
                let shown = || Arc::from(String::from_utf8_lossy(&state));
                (state.clone(), option.unwrap_or_else(shown))
            }
            _ => (Vec::new(), Arc::default()),
        };
        Some(Widget {
            page,
            index,
            area,
            is_shown: flags & NOT_SHOWN == 0,
            label,
            style: Arc::new(style),
            state,
            id: None,
            between: Vec::new(),
        })
    }

    /// Returns the font of this name and the one for characters that it does not have.
    fn font(&mut self, widget: &Dict<'a>, name: &[u8]) -> (usize, usize) {
        let in_resources = |resources: Option<Dict<'a>>| {
            let fonts = resources?.get::<Dict<'_>>(FONT)?;
            Some((fonts.get_ref(name), fonts.get::<Dict<'_>>(name)?))
        };
        let found = in_resources(self.form.get::<Dict<'_>>(DR)).or_else(|| {
            // Some forms only have it in the pictures of their fields.
            let picture = widget.get::<Dict<'_>>(AP)?.get::<Stream<'_>>(N)?;
            in_resources(picture.dict().get::<Dict<'_>>(RESOURCES)).filter(|(id, _)| id.is_some())
        });
        let base = found
            .as_ref()
            .and_then(|(_, dict)| dict.get::<Name<'_>>(b"BaseFont"));
        let base = base.map_or_else(|| name.to_vec(), |base| base.as_ref().to_vec());
        let similar = face::standard_by_name(&base)
            .or_else(|| face::standard_by_name(name))
            .filter(|nth| *nth < face::signs())
            .unwrap_or_else(|| face::standard_like(&base));
        let fallback = self.fonts.add(Source::Standard(similar), None);
        let font = match found {
            Some((Some(id), dict)) => self.fonts.add(Source::Object(id.into()), Some(dict)),
            Some((None, dict)) => self.fonts.add(Source::Named(name.to_vec()), Some(dict)),
            None => fallback,
        };
        (font, fallback)
    }

    /// Returns the fonts of the pictures that the file has of a field, if its text has characters
    /// that the standard fonts lack. Programs bring a font of their own for these, and the form
    /// itself does not know it.
    fn spare_fonts(
        &mut self,
        field: &Field,
        dicts: &HashMap<(u32, usize), &Dict<'a>>,
    ) -> Vec<usize> {
        /// More than that are not there for the text of one field.
        const MOST: usize = 8;
        let is_usual = |text: &str| text.chars().all(|c| c.is_control() || face::is_usual(c));
        let labels = field.kind.options().iter().map(|option| &*option.label);
        let shown = field.shown(&field.value);
        let is_text = field.kind.is_written() || !field.kind.options().is_empty();
        if !is_text || labels.chain([&*shown]).all(is_usual) {
            return Vec::new();
        }
        let mut spare = Vec::new();
        for widget in &field.widgets {
            let dict = dicts.get(&(widget.page, widget.index));
            let pictures = dict.and_then(|dict| dict.get::<Dict<'_>>(AP));
            let Some(pictures) = pictures else { continue };
            let Some(picture) = pictures.get_ref(N).map(ObjectIdentifier::from) else {
                continue;
            };
            let stream = self.pdf.xref().get::<Stream<'_>>(picture);
            let resources = stream.and_then(|stream| stream.dict().get::<Dict<'_>>(RESOURCES));
            let fonts = resources.and_then(|resources| resources.get::<Dict<'_>>(FONT));
            for name in fonts.iter().flat_map(Dict::keys) {
                let fonts = fonts.as_ref().and_then(|fonts| {
                    let dict = fonts.get::<Dict<'_>>(name.as_ref())?;
                    Some((fonts.get_ref(name.as_ref()), dict))
                });
                let Some((id, dict)) = fonts else { continue };
                if dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(b"Type3") {
                    continue;
                }
                let source = match id {
                    Some(id) => Source::Object(id.into()),
                    None => Source::InPicture(picture, name.as_ref().to_vec()),
                };
                let font = self.fonts.add_as(source, Some(dict), true);
                let is_known = [widget.style.font, widget.style.fallback].contains(&font);
                if !is_known && !spare.contains(&font) && spare.len() < MOST {
                    spare.push(font);
                }
            }
        }
        spare
    }

    /// Fits value and widgets of a field together, now that all of them are there.
    fn finish(&self, field: &mut Field, dicts: &HashMap<(u32, usize), &Dict<'a>>) {
        let dict = |widget: &Widget| dicts.get(&(widget.page, widget.index)).copied();
        if matches!(field.kind, FieldKind::CheckBox | FieldKind::Radio { .. }) {
            // What is switched on can be seen, whatever the value says.
            let states: Vec<Option<Vec<u8>>> = field
                .widgets
                .iter()
                .map(|widget| Some(dict(widget)?.get::<Name<'_>>(AS)?.as_ref().to_vec()))
                .collect();
            let is_on = |(widget, state): (&Widget, &Option<Vec<u8>>)| match state {
                Some(state) => *state == widget.state,
                None => false,
            };
            let on = field.widgets.iter().zip(&states).position(is_on);
            let on = on.or_else(|| {
                let FieldValue::Text(named) = &field.value else {
                    return None;
                };
                let mut all = field.widgets.iter().zip(&states);
                all.position(|(widget, state)| {
                    state.is_none() && !named.is_empty() && widget.state == named.as_bytes()
                })
            });
            field.had_value |= on.is_some();
            field.value = on.map_or(FieldValue::Button(None), |on| field.switched_on(on));
        }
        let mut is_undrawn = false;
        for widget in &field.widgets {
            let Some(dict) = dict(widget) else { continue };
            let picture = picture(dict);
            let has_text = matches!(&picture, Picture::One(stream) if has_text(stream));
            let is_plain = widget.style.background.is_empty() && widget.style.border.is_empty();
            let is_missing = match (&field.kind, &picture) {
                (FieldKind::Signature, _) => false,
                (FieldKind::CheckBox | FieldKind::Radio { .. }, Picture::States(states)) => {
                    let is_on = dict.get::<Name<'_>>(AS).as_deref() == Some(&widget.state[..]);
                    is_on && states.get::<Stream<'_>>(widget.state.as_slice()).is_none()
                }
                (_, Picture::None) => {
                    let caption = matches!(field.kind, FieldKind::PushButton)
                        && !widget.style.caption.is_empty();
                    !is_plain || !field.value.is_empty() || caption
                }
                (FieldKind::CheckBox | FieldKind::Radio { .. } | FieldKind::PushButton, _) => false,
                (_, _) => {
                    field.had_value |= has_text;
                    field.has_drawn_text |= has_text;
                    self.needs_pictures && (has_text || !field.value.is_empty())
                }
            };
            is_undrawn |= is_missing && widget.is_shown;
        }
        // One without an object of its own cannot get a picture either, unless it is a widget alone.
        field.is_undrawn = is_undrawn;
    }

    /// Returns whether scripts work out the value of some field.
    fn calculates(&self, tree: &Tree<'a>) -> bool {
        let order = self.form.get::<Array<'_>>(CO);
        if order.is_some_and(|order| order.raw_iter().next().is_some()) {
            return true;
        }
        tree.branches.iter().any(|branch| {
            let actions = branch.dict.get::<Dict<'_>>(AA);
            actions.is_some_and(|actions| actions.contains_key(b"C"))
        })
    }

    /// Returns the order in which the Tab key goes through the fields of each page. Of the buttons
    /// of which only one can be switched on, it is one place.
    fn order(&self, fields: &[Field]) -> Order {
        let mut order: HashMap<u32, Vec<(FieldId, u32)>> = HashMap::new();
        for (field, id) in fields.iter().zip(0..) {
            for (widget, nth) in field.widgets.iter().zip(0..) {
                if widget.is_shown {
                    order.entry(widget.page).or_default().push((id, nth));
                }
            }
        }
        for (page, order) in &mut order {
            let widget = |(id, nth): &(FieldId, u32)| &fields[*id as usize].widgets[*nth as usize];
            order.sort_by_key(|place| widget(place).index);
            let page = self.pdf.pages().get(*page as usize);
            let tabs = page.and_then(|page| page.raw().get::<Name<'_>>(b"Tabs"));
            let (is_rows, is_columns) = match tabs.as_deref() {
                Some(b"R") => (true, false),
                Some(b"C") => (false, true),
                _ => (false, false),
            };
            if is_rows || is_columns {
                let along = |place: &(FieldId, u32)| {
                    let [left, top, right, bottom] = widget(place).area.bounds();
                    match is_rows {
                        true => ([top, bottom], left),
                        false => ([left, right], top),
                    }
                };
                *order = in_lines(order, along);
            }
        }
        order
    }
}

/// Sorts `places` line by line. `along` returns how far each reaches across the lines, and where it
/// is in its line.
fn in_lines<T: Copy>(places: &[T], along: impl Fn(&T) -> ([f32; 2], f32)) -> Vec<T> {
    let mut sorted: Vec<_> = places.iter().map(|place| (along(place), *place)).collect();
    sorted.sort_by(|((a, _), _), ((b, _), _)| a[0].total_cmp(&b[0]));
    let mut lines: Vec<(f32, Vec<(f32, T)>)> = Vec::new();
    for (([start, end], at), place) in sorted {
        // Whatever begins above the middle of a line belongs to it.
        match lines.last_mut().filter(|(middle, _)| start < *middle) {
            Some((_, line)) => line.push((at, place)),
            None => lines.push(((start + end) / 2.0, vec![(at, place)])),
        }
    }
    let lines = lines.into_iter().flat_map(|(_, mut line)| {
        line.sort_by(|(a, _), (b, _)| a.total_cmp(b));
        line.into_iter().map(|(_, place)| place)
    });
    lines.collect()
}

/// Gives names to the buttons of a field that have none, because the file has no pictures of them.
fn number_states(field: &mut Field) {
    let is_radio = matches!(field.kind, FieldKind::Radio { .. });
    if !is_radio && field.kind != FieldKind::CheckBox {
        return;
    }
    let used: HashSet<Vec<u8>> = field.widgets.iter().map(|w| w.state.clone()).collect();
    for (nth, widget) in field.widgets.iter_mut().enumerate() {
        if !widget.state.is_empty() {
            continue;
        }
        let mut names = (nth..).map(|nth| nth.to_string().into_bytes());
        widget.state = match is_radio {
            true => names.find(|name| !used.contains(name)).unwrap_or_default(),
            // That is what the standard proposes.
            false => b"Yes".to_vec(),
        };
    }
}

/// The picture that a file has of a widget.
pub enum Picture<'a> {
    None,
    One(Stream<'a>),
    /// One for each state of a button.
    States(Dict<'a>),
}

/// Returns the usual picture of a widget.
pub fn picture<'a>(widget: &Dict<'a>) -> Picture<'a> {
    let pictures = widget.get::<Dict<'_>>(AP);
    match pictures.and_then(|pictures| pictures.get::<Object<'_>>(N)) {
        Some(Object::Stream(stream)) => Picture::One(stream),
        Some(Object::Dict(states)) => Picture::States(states),
        _ => Picture::None,
    }
}

/// Returns whether a picture shows any text.
fn has_text(picture: &Stream<'_>) -> bool {
    picture
        .decoded()
        .is_ok_and(|data| crate::find(&data, b"BT").is_some())
}

/// Returns what a button is called when it is switched on: the name of a picture other than that of
/// the button switched off. Returns an empty name if the file does not say.
fn state_name(widget: &Dict<'_>) -> Vec<u8> {
    let named = |states: Dict<'_>| {
        let mut names = states.keys().filter(|name| name.as_ref() != b"Off");
        names.next().map(|name| name.as_ref().to_vec())
    };
    let pictures = widget.get::<Dict<'_>>(AP);
    let states = |key: &[u8]| {
        let states = pictures.as_ref()?.get::<Object<'_>>(key)?;
        match states {
            Object::Dict(states) => named(states),
            _ => None,
        }
    };
    // That it is switched on now tells as well.
    let now = || {
        let state = widget.get::<Name<'_>>(AS)?;
        (state.as_ref() != b"Off").then(|| state.as_ref().to_vec())
    };
    states(N)
        .or_else(|| states(b"D"))
        .or_else(now)
        .unwrap_or_default()
}

/// Reads an option: its text, or its value and its text.
fn choice(option: Object<'_>) -> Option<Choice> {
    let read = |text: PdfString<'_>| clean(&decode_text(text.as_bytes()));
    // What goes into the file has to be whole.
    let choice = |value: String, label: Option<String>| {
        let label = label.as_ref().unwrap_or(&value);
        let label: String = label.chars().take(MAX_NAME).collect();
        Some(Choice {
            label: label.into(),
            value: value.into(),
        })
    };
    match option {
        Object::String(text) => choice(read(text), None),
        Object::Array(pair) => {
            let mut pair = pair.filter_iter::<PdfString<'_>>().map(read);
            choice(pair.next()?, pair.next())
        }
        _ => None,
    }
}

/// Reads what is in a field. Of buttons, it is the name of the state as a text.
fn read_value(
    kind: &FieldKind,
    value: Option<Object<'_>>,
    indices: Option<&Array<'_>>,
    top: u32,
) -> FieldValue {
    match kind {
        FieldKind::Combo { options, .. } | FieldKind::List { options, .. } => {
            let texts: Vec<String> = match &value {
                Some(value) => texts(value),
                None => Vec::new(),
            };
            let marked: Vec<u32> = indices
                .iter()
                .flat_map(|i| i.filter_iter::<u32>())
                .collect();
            let mut chosen = Vec::new();
            for text in texts.iter().filter(|text| !text.is_empty()) {
                let is_it = |i: &u32| {
                    let option = options.get(*i as usize);
                    option.is_some_and(|option| *option.value == **text)
                };
                let by_label = || options.iter().position(|option| *option.label == **text);
                // Several can have the same value, and then the numbers tell which one is meant.
                let found = marked
                    .iter()
                    .copied()
                    .find(|i| is_it(i) && !chosen.contains(i));
                let found = found.or_else(|| (0..options.len() as u32).find(is_it));
                chosen.extend(found.or_else(|| by_label().map(|i| i as u32)));
            }
            chosen.sort_unstable();
            chosen.dedup();
            let own = texts
                .first()
                .filter(|text| !text.is_empty() && chosen.is_empty());
            match (kind, own) {
                (FieldKind::Combo { .. }, Some(text)) => FieldValue::text(text.as_str()),
                (FieldKind::Combo { .. }, None) => {
                    chosen.truncate(1);
                    FieldValue::Options {
                        chosen: chosen.into(),
                        top: 0,
                    }
                }
                _ => FieldValue::Options {
                    chosen: chosen.into(),
                    top: top.min(options.len().saturating_sub(1) as u32),
                },
            }
        }
        _ => FieldValue::text(value.as_ref().map(texts).unwrap_or_default().join(", ")),
    }
}

/// Returns what a value of a field says: its text, or all of those in a list. Everything else has
/// none.
pub fn texts(value: &Object<'_>) -> Vec<String> {
    let text = match value {
        Object::Array(all) => {
            let all = all.filter_iter::<Object<'_>>();
            let is_list = |value: &Object<'_>| matches!(value, Object::Array(_));
            return all
                .filter(|v| !is_list(v))
                .flat_map(|v| texts(&v))
                .collect();
        }
        Object::String(text) => decode_text(text.as_bytes()),
        Object::Name(name) => String::from_utf8_lossy(name.as_ref()).into_owned(),
        Object::Number(number) => number.as_f64().to_string(),
        // Long texts can be in a stream.
        Object::Stream(stream) => {
            let data = stream.decoded();
            data.map_or_else(|_| String::new(), |data| decode_text(&data))
        }
        _ => return Vec::new(),
    };
    vec![clean(&text)]
}

/// Reads a text of a dictionary on one line, or returns `None` if it is missing or empty.
fn text(dict: &Dict<'_>, key: &[u8], most: usize) -> Option<String> {
    let text = dict.get::<PdfString<'_>>(key)?;
    let bytes = text.as_bytes();
    let text = clean(&decode_text(&bytes[..bytes.len().min(4 * most)]));
    let words: Vec<&str> = text.split_whitespace().collect();
    let text: String = words.join(" ").chars().take(most).collect();
    (!text.is_empty()).then_some(text)
}

/// Returns the annotations of a page that are widgets, by their places in its list.
pub fn widgets_on<'a>(page: &Page<'a>) -> Vec<(usize, Item<'a>)> {
    if !page.raw().contains_key(ANNOTS) {
        return Vec::new();
    }
    let items = List::of(page).0.into_iter().enumerate();
    let is_it = |(_, item): &(usize, Item<'_>)| item.dict.as_ref().is_some_and(is_widget);
    items.filter(is_it).collect()
}
