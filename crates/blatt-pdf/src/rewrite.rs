//! Writes a file anew with all the objects that are still in use, and only those.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{DefaultHasher, Hasher};

use blatt_crypt::Cipher;
use hayro_syntax::Pdf;
use hayro_syntax::metadata::Metadata;
use hayro_syntax::object::dict::keys::{
    ACRO_FORM, ANNOTS, FIELDS, INFO, LENGTH, PAGE, PAGES, PERMS, PIECE_INFO, TYPE,
};
use hayro_syntax::object::{DateTime, Dict, MaybeRef, Name, Object, ObjectIdentifier};
use miniz_oxide::deflate::compress_to_vec_zlib;

use crate::annotation::Drawing;
use crate::existing::List;
use crate::form::{self, Filled};
use crate::pages::{self, Heritage, Position};
use crate::protection::{self, Protection};
use crate::traces::{Entries, Traces};
use crate::value::Value;
use crate::write::{self, Reference, References};
use crate::xref::{self, PACKING, Place};
use crate::{Changes, EditError, MAX_LEN, Original, Version, id, parse_header, signed};

/// How many objects are packed together. A reader has to unpack all of them to get at one.
const PACKED_TOGETHER: usize = 200;
/// The first version of PDF with packed objects.
const PACKED_SINCE: Version = Version { major: 1, minor: 5 };

pub fn rewrite(original: &Original, changes: &Changes) -> Result<Vec<u8>, EditError> {
    let pdf = &original.pdf;
    let heritage = Heritage::of_all(pdf)?;
    let old_tree = pages::tree_id(pdf).ok_or(EditError::NoPageTree)?;
    let old_catalog = pdf.xref().root_id();
    let trailer = original.newest.as_ref();
    let trailer = trailer.and_then(|newest| newest.trailer(&original.data));

    let protection = original.protection.as_ref();
    let mut numbers = Numbers {
        is_encrypted: protection.is_some(),
        ..Numbers::default()
    };
    let mut file = File::new(&original.data, protection)?;
    let [catalog, tree] = [numbers.next(), numbers.next()];
    numbers.places.insert(old_catalog, Some(catalog));
    numbers.places.insert(old_tree, Some(tree));
    // Whatever refers to a page that is left out must not bring it back.
    let ids: Vec<_> = pdf
        .pages()
        .iter()
        .map(|page| pages::own_id(pdf, page))
        .collect();
    numbers
        .places
        .extend(ids.iter().flatten().map(|id| (*id, None)));
    let mut edited = numbers.edited(pdf, changes)?;
    let mut filled = match changes.filling() {
        Some(filling) => form::fill(pdf, original.form(), &filling, || Ok(numbers.next()))?,
        None => Filled::default(),
    };
    edited.extend(filled.moved.iter().map(|(place, new)| (*place, *new)));
    let mut traces = Traces::find(pdf, &heritage, changes, &edited, &filled);
    fill_in(pdf, &mut traces, &mut filled);
    numbers
        .places
        .extend(traces.gone.iter().map(|id| (*id, None)));
    let mut kids = Vec::with_capacity(changes.pages.len());
    for page in &changes.pages {
        let kid = numbers.next();
        kids.push(kid);
        if let Some(id) = ids[page.source] {
            numbers.places.insert(id, Some(kid));
        }
    }

    let dict = pdf
        .xref()
        .get::<Dict<'_>>(old_catalog)
        .ok_or(EditError::Unreadable)?;
    let mut body = b"<</Type/Catalog/Pages".to_vec();
    write::reference(&mut body, tree);
    let mut entries = traces.catalog;
    entries.extend([(TYPE, None), (PAGES, None)]);
    Value::with(&dict, entries).write_entries(&mut body, &mut numbers);
    body.extend(b">>");
    match protection {
        // Packed, the PDF reader of Windows does not find it in files that need a password.
        Some(protection) => file.add_apart(protection, catalog, &body),
        None => file.add(catalog, &body, &mut numbers),
    }

    for (new, value) in filled.added {
        let mut body = Vec::new();
        value.write(&mut body, &mut numbers);
        match value {
            Value::Stream { data, .. } => file.add_stream(new, &body, &data),
            _ => file.add(new, &body, &mut numbers),
        }
    }

    let mut body = Vec::new();
    pages::write_tree(&mut body, &kids);
    file.add(tree, &body, &mut numbers);

    for (change, kid) in changes.pages.iter().zip(kids) {
        let source = change.source;
        let page = &pdf.pages()[source];
        let mut entries = traces.pages.remove(&source).unwrap_or_default();
        let old = List::of(page);
        for (index, successor) in old.edited(change, page)? {
            let Some(place) = edited.get(&(source, index)) else {
                continue;
            };
            let appearance = successor.drawing.is_some().then(|| numbers.next());
            let (value, drawing) = successor.into_value(appearance);
            let mut body = Vec::new();
            value.write(&mut body, &mut numbers);
            file.add(*place, &body, &mut numbers);
            if let Some((drawing, appearance)) = drawing.zip(appearance) {
                file.add_stream(appearance, &drawing.appearance, &drawing.content);
            }
        }
        if !change.annotations.is_empty() {
            let mut list = match entries.remove(ANNOTS) {
                Some(Some(Value::Array(list))) => list,
                Some(_) => Vec::new(),
                None => old
                    .0
                    .into_iter()
                    .map(|item| Value::Old(item.value))
                    .collect(),
            };
            for annotation in &change.annotations {
                let drawing = Drawing::new(annotation, 1.0, page, change.quarter_turns)?;
                let [new, appearance] = [numbers.next(), numbers.next()];
                let mut body = Vec::new();
                let value = drawing.annotation(annotation, page, kid, appearance);
                value.write(&mut body, &mut numbers);
                file.add(new, &body, &mut numbers);
                file.add_stream(appearance, &drawing.appearance, &drawing.content);
                list.push(Value::New(new));
            }
            entries.insert(ANNOTS, Some(Value::Array(list)));
        }
        let heritage = &heritage[source];
        let position = Some(&Position { tree, heritage });
        let mut body = Vec::new();
        pages::write(&mut body, page, change, position, &entries, &mut numbers);
        file.add(kid, &body, &mut numbers);
    }

    let mut entries = b"/Root".to_vec();
    write::reference(&mut entries, catalog);
    let mut info = Vec::new();
    match trailer.as_ref().and_then(|trailer| about(pdf, trailer)) {
        Some(dict) => write::entries(&mut info, &dict, &[], &mut numbers),
        // hayro does not tell which trailer it has found, but what that says about the file.
        None => describe(&mut info, pdf.metadata()),
    }
    if !info.is_empty() {
        let number = numbers.next();
        file.add(number, &[b"<<", &info[..], b">>"].concat(), &mut numbers);
        entries.extend(b"/Info");
        write::reference(&mut entries, number);
    }

    let has_deleted = changes.pages.len() < pdf.pages().len();
    // Each object names others, until all that can be reached are written.
    while let Some((id, new)) = numbers.todo.pop_front() {
        let mut body = Vec::new();
        if let Some(value) = traces.changed.get(&id) {
            value.write(&mut body, &mut numbers);
            match value {
                Value::Stream { data, .. } => {
                    let cipher = protection.map_or(Cipher::None, |p| p.usual_cipher(id));
                    file.add_stream_with(cipher, new, &body, data);
                }
                _ => file.add(new, &body, &mut numbers),
            }
            continue;
        }
        match pdf.xref().get::<Object<'_>>(id) {
            Some(Object::Stream(stream)) => {
                let (data, cipher) = protection::read(protection, &original.data, &stream)?;
                // What programs keep for themselves can tell about deleted pages.
                let except: &[&[u8]] = match has_deleted {
                    true => &[LENGTH, PIECE_INFO],
                    false => &[LENGTH],
                };
                write::entries(&mut body, stream.dict(), except, &mut numbers);
                file.add_stream_with(cipher, new, &body, &data);
                if file.out.len() > MAX_LEN {
                    return Err(EditError::TooLarge);
                }
                continue;
            }
            // All pages that belong to the new file are already in it.
            Some(Object::Dict(dict)) if is_page_or_tree(&dict) => body.extend(b"null"),
            Some(object) => write::object(&mut body, &object, &mut numbers),
            None => body.extend(b"null"),
        }
        file.add(new, &body, &mut numbers);
    }
    file.pack(&mut numbers);

    let mut first = trailer.as_ref().and_then(id::first);
    if let Some(protection) = protection {
        let number = numbers.next();
        file.add_open(number, &protection.dict);
        entries.extend(b"/Encrypt");
        write::reference(&mut entries, number);
        // Even if there is none, since that belongs to the key as well.
        first = Some(protection.id.clone());
    }
    if let Some(error) = file.error {
        return Err(error);
    }
    id::write(&mut entries, first.as_deref(), file.content);
    let stream = numbers.next();
    let size = numbers.count + 1;
    file.places.insert(0, Place::Free);
    let mut out = file.out;
    xref::write(&mut out, 0, Some(stream), file.places, size, &entries)
        .filter(|()| out.len() <= MAX_LEN)
        .ok_or(EditError::TooLarge)?;
    Ok(out)
}

/// Brings what fields have now together with what becomes of them because of deleted pages.
fn fill_in<'a>(pdf: &'a Pdf, traces: &mut Traces<'a>, filled: &mut Filled<'a>) {
    traces
        .catalog
        .extend(signed::without_rights(pdf).map(|rights| (PERMS, rights)));
    let as_it_was = |dict: &Dict<'a>| Value::with(dict, Entries::new());
    for (id, change) in std::mem::take(&mut filled.changed) {
        if traces.gone.contains(&id) {
            continue;
        }
        let old = || pdf.xref().get::<Dict<'_>>(id).map(|dict| as_it_was(&dict));
        if let Some(value) = traces.changed.remove(&id).or_else(old) {
            traces.changed.insert(id, change.apply(value));
        }
    }
    if !filled.changes_form() {
        return;
    }
    traces.catalog.extend(filled.of_catalog());
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id());
    let catalog = catalog.unwrap_or_default();
    let form = catalog.get::<Dict<'_>>(ACRO_FORM).unwrap_or_default();
    let mut id = catalog.get_ref(ACRO_FORM).map(ObjectIdentifier::from);
    let value = match traces.catalog.remove(ACRO_FORM) {
        // None of the fields that it has listed is left.
        Some(None) => Value::with(&form, Entries::from([(FIELDS, Some(Value::Array(vec![])))])),
        Some(Some(Value::Dict(entries))) => {
            id = None;
            Value::Dict(entries)
        }
        _ => {
            let changed = id.and_then(|id| traces.changed.remove(&id));
            changed.unwrap_or_else(|| as_it_was(&form))
        }
    };
    let value = filled.form(value, &form);
    match id {
        Some(id) => {
            traces.changed.insert(id, value);
        }
        None => {
            traces.catalog.insert(ACRO_FORM, Some(value));
        }
    }
}

/// Returns what the file says about itself, for example its title.
fn about<'a>(pdf: &'a Pdf, trailer: &Dict<'a>) -> Option<Dict<'a>> {
    match trailer.get_raw::<Dict<'_>>(INFO)? {
        // The trailer has been read on its own, so it does not find any objects.
        MaybeRef::Ref(id) => pdf.xref().get::<Dict<'_>>(id.into()),
        MaybeRef::NotRef(dict) => Some(dict),
    }
}

fn is_page_or_tree(dict: &Dict<'_>) -> bool {
    matches!(dict.get::<Name<'_>>(TYPE).as_deref(), Some(PAGE | PAGES))
}

/// Gives the objects new numbers, in the order in which others name them.
#[derive(Default)]
struct Numbers {
    /// The highest number so far.
    count: u32,
    /// The new places of old objects, with `None` for those that have to go.
    places: HashMap<ObjectIdentifier, Option<Reference>>,
    /// Objects that have a number but are not written yet.
    todo: VecDeque<(ObjectIdentifier, Reference)>,
    is_encrypted: bool,
}

impl Numbers {
    fn next(&mut self) -> Reference {
        self.count += 1;
        Reference::first(self.count)
    }

    /// Gives new numbers to the annotations that are edited, by page and place in its list.
    /// Whatever refers to them finds them there.
    fn edited(
        &mut self,
        pdf: &Pdf,
        changes: &Changes,
    ) -> Result<HashMap<(usize, usize), Reference>, EditError> {
        let mut edited = HashMap::new();
        for change in changes.pages.iter().filter(|page| !page.revised.is_empty()) {
            let page = &pdf.pages()[change.source];
            let list = List::of(page);
            for (index, _) in list.edited(change, page)? {
                let place = self.next();
                if let Some(id) = list.0[index].id {
                    self.places.insert(id, Some(place));
                }
                edited.insert((change.source, index), place);
            }
        }
        Ok(edited)
    }
}

impl References for Numbers {
    fn find(&mut self, id: ObjectIdentifier) -> Option<Reference> {
        if let Some(place) = self.places.get(&id) {
            return *place;
        }
        let new = self.next();
        self.places.insert(id, Some(new));
        self.todo.push_back((id, new));
        Some(new)
    }

    fn is_encrypted(&self) -> bool {
        self.is_encrypted
    }
}

/// The new file so far.
struct File<'a> {
    out: Vec<u8>,
    places: BTreeMap<u32, Place>,
    /// Numbers and bodies of objects that are waiting to be packed.
    waiting: Vec<(u32, Vec<u8>)>,
    /// All that has been written but the data of streams, which stays as it was.
    content: DefaultHasher,
    /// Encrypts the objects before they are written, unless it is `None`.
    protection: Option<&'a Protection>,
    /// Why an object is missing, which makes the whole file useless.
    error: Option<EditError>,
}

impl<'a> File<'a> {
    /// Starts a file that takes the place of `original`.
    fn new(original: &[u8], protection: Option<&'a Protection>) -> Result<Self, EditError> {
        let version = parse_header(original).map_or(PACKED_SINCE, |(_, version)| version);
        let mut out = Vec::with_capacity(original.len());
        // Bytes that no text has, so that nobody takes the file for one.
        out.extend(format!("%PDF-{}\n%", version.max(PACKED_SINCE)).as_bytes());
        out.extend(b"\xE2\xE3\xCF\xD3\n");
        let mut content = DefaultHasher::new();
        if protection.is_some() {
            // Otherwise anybody could check a guess at the content by its hash.
            content.write(&blatt_crypt::random::<16>()?);
        }
        Ok(Self {
            out,
            places: BTreeMap::new(),
            waiting: Vec::new(),
            content,
            protection,
            error: None,
        })
    }

    /// Adds an object that is no stream; `numbers` has one for the stream it gets packed into.
    fn add(&mut self, reference: Reference, body: &[u8], numbers: &mut Numbers) {
        self.content.write(body);
        if let Some(protection) = self.protection.filter(|p| !p.key.packs()) {
            return self.add_apart(protection, reference, body);
        }
        self.waiting.push((reference.number, body.to_vec()));
        if self.waiting.len() == PACKED_TOGETHER {
            self.pack(numbers);
        }
    }

    /// Adds an object that is no stream and encrypts its strings, instead of packing it.
    fn add_apart(&mut self, protection: &Protection, reference: Reference, body: &[u8]) {
        match protection.strings(reference, body) {
            Ok(body) => self.add_open(reference, &body),
            Err(e) => self.error = Some(e),
        }
    }

    /// Adds a stream with `entries` in its dictionary, which go without the length.
    fn add_stream(&mut self, reference: Reference, entries: &[u8], data: &[u8]) {
        let cipher = self.protection.map_or(Cipher::None, |p| p.key.streams());
        self.add_stream_with(cipher, reference, entries, data);
    }

    /// Adds a stream whose data is encrypted with `cipher`.
    fn add_stream_with(
        &mut self,
        cipher: Cipher,
        reference: Reference,
        entries: &[u8],
        data: &[u8],
    ) {
        self.content.write(entries);
        let Some(protection) = self.protection else {
            return self.add_written(reference, |out| write::stream(out, entries, data));
        };
        let entries = protection.strings(reference, entries);
        match (entries, protection.data(cipher, reference, data)) {
            (Ok(entries), Ok(data)) => {
                self.add_written(reference, |out| write::stream(out, &entries, &data));
            }
            (Err(e), _) | (_, Err(e)) => self.error = Some(e),
        }
    }

    /// Adds an object that is no stream, and that nobody encrypts any more.
    fn add_open(&mut self, reference: Reference, body: &[u8]) {
        self.add_written(reference, |out| out.extend(body));
    }

    fn add_written(&mut self, reference: Reference, body: impl FnOnce(&mut Vec<u8>)) {
        // Beyond this, the file is given up anyway.
        let position = u32::try_from(self.out.len()).unwrap_or(u32::MAX);
        let generation = reference.generation;
        let place = Place::At {
            position,
            generation,
        };
        self.places.insert(reference.number, place);
        write::indirect(&mut self.out, reference, body);
    }

    /// Packs the objects that are waiting for it into one stream.
    fn pack(&mut self, numbers: &mut Numbers) {
        if self.waiting.is_empty() {
            return;
        }
        let stream = numbers.next();
        let count = self.waiting.len();
        let (mut index, mut bodies) = (Vec::new(), Vec::new());
        for (i, (number, body)) in self.waiting.drain(..).enumerate() {
            write::integer(&mut index, number);
            write::integer(&mut index, bodies.len() as i64);
            bodies.extend(body);
            bodies.push(b'\n');
            let place = Place::Packed {
                stream: stream.number,
                index: i as u16,
            };
            self.places.insert(number, place);
        }
        index.push(b'\n');
        let mut entries = b"/Type/ObjStm/Filter/FlateDecode/N".to_vec();
        write::integer(&mut entries, count as i64);
        entries.extend(b"/First");
        write::integer(&mut entries, index.len() as i64);
        index.extend(bodies);
        self.add_stream(stream, &entries, &compress_to_vec_zlib(&index, PACKING));
    }
}

/// Writes the entries of a dictionary that says about a file what hayro has read there.
fn describe(out: &mut Vec<u8>, metadata: &Metadata) {
    let texts = [
        ("Title", &metadata.title),
        ("Author", &metadata.author),
        ("Subject", &metadata.subject),
        ("Keywords", &metadata.keywords),
        ("Creator", &metadata.creator),
        ("Producer", &metadata.producer),
    ];
    for (key, text) in texts {
        if let Some(text) = text {
            write::name(out, key.as_bytes());
            write::string(out, text);
        }
    }
    let dates = [
        ("CreationDate", &metadata.creation_date),
        ("ModDate", &metadata.modification_date),
    ];
    for (key, date) in dates {
        if let Some(date) = date {
            write::name(out, key.as_bytes());
            write::string(out, date_text(date).as_bytes());
        }
    }
}

fn date_text(date: &DateTime) -> String {
    let DateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
        utc_offset_hour,
        utc_offset_minute,
    } = date;
    let sign = if *utc_offset_hour < 0 { '-' } else { '+' };
    let offset = utc_offset_hour.unsigned_abs();
    format!(
        "D:{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}\
         {sign}{offset:02}'{utc_offset_minute:02}'"
    )
}
