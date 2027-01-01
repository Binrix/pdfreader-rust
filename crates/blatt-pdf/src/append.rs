//! Appends changes to a file and leaves everything before them as it is.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::Arc;

use hayro_syntax::Pdf;
use hayro_syntax::object::Dict;
use hayro_syntax::object::dict::keys::{
    ACRO_FORM, ANNOTS, DECODE_PARMS, FILTER, ID, INDEX, LENGTH, PERMS, PREV, SIZE, TYPE, W,
    XREF_STM,
};

use crate::annotation::Drawing;
use crate::existing::{Item, List};
use crate::form::{self, Filled};
use crate::pages::{self, Heritage, Position};
use crate::traces::{Entries, Traces};
use crate::value::Value;
use crate::write::{self, Reference, Unchanged};
use crate::xref::{self, Form, HIGHEST_NUMBER, Newest, Place};
use crate::{Changes, EditError, Original, Page, id, signed};

pub fn append(original: &Original, changes: &Changes) -> Result<Arc<[u8]>, EditError> {
    let (data, pdf) = (&original.data, &original.pdf);
    let newest = original.newest.as_ref().ok_or(EditError::Damaged)?;
    let trailer = newest.trailer(data).ok_or(EditError::Damaged)?;

    let ids: Vec<_> = changes
        .pages
        .iter()
        .map(|page| pages::own_id(pdf, &pdf.pages()[page.source]).and_then(Reference::to))
        .collect();
    let sources = changes.pages.iter().map(|page| page.source);
    let is_reordered = !sources.eq(0..original.page_count());
    let mut unchanged = Unchanged {
        is_encrypted: original.protection.is_some(),
    };
    let mut tail = Tail::new(original, newest);
    let mut filled = match changes.filling() {
        Some(filling) => form::fill(pdf, original.form(), &filling, || tail.new_reference())?,
        None => Filled::default(),
    };
    let has_moved = |page: &Page| {
        filled
            .moved
            .keys()
            .any(|(source, _)| *source == page.source)
    };
    let is_changed = |page: &Page| page.is_changed() || has_moved(page);
    // A page that is only a part of the tree cannot change without the tree.
    let needs_tree = is_reordered
        || changes
            .pages
            .iter()
            .zip(&ids)
            .any(|(page, id)| is_changed(page) && id.is_none());
    let tree = match needs_tree {
        true => {
            let id = pages::tree_id(pdf).and_then(Reference::to);
            Some((id.ok_or(EditError::Damaged)?, Heritage::of_all(pdf)?))
        }
        false => None,
    };
    let mut kids = Vec::new();
    for (change, id) in changes.pages.iter().zip(ids) {
        let page = &pdf.pages()[change.source];
        let position = tree.as_ref().map(|(tree, heritage)| Position {
            tree: *tree,
            heritage: &heritage[change.source],
        });
        let is_moved = position
            .as_ref()
            .is_some_and(|position| id.is_none() || !position.is_the_old_one(page.raw()));
        let id = match id {
            Some(id) => id,
            // Only listed in the tree, which stays as it is.
            None if tree.is_none() => continue,
            None => tail.new_reference()?,
        };
        kids.push(id);
        if !is_changed(change) && !is_moved {
            continue;
        }
        let mut entries = Entries::new();
        if !change.annotations.is_empty() || !change.revised.is_empty() || has_moved(change) {
            let annotations = annotations(&mut tail, pdf, change, id, &filled, &mut unchanged)?;
            entries.insert(ANNOTS, annotations);
        }
        let position = position.as_ref();
        tail.add(id, |out| {
            pages::write(out, page, change, position, &entries, &mut unchanged);
        })?;
    }
    if let Some((tree, _)) = tree {
        tail.add(tree, |out| pages::write_tree(out, &kids))?;
    }
    for (reference, value) in std::mem::take(&mut filled.added) {
        let mut body = Vec::new();
        value.write(&mut body, &mut unchanged);
        match value {
            Value::Stream { data, .. } => tail.add_stream(reference, &body, &data)?,
            _ => tail.add(reference, |out| out.extend(body))?,
        }
    }
    for (id, change) in std::mem::take(&mut filled.changed) {
        let dict = pdf.xref().get::<Dict<'_>>(id);
        let (dict, id) = dict.zip(Reference::to(id)).ok_or(EditError::Damaged)?;
        let value = change.apply(Value::with(&dict, Entries::new()));
        tail.add(id, |out| value.write(out, &mut unchanged))?;
    }
    // Labels count the pages in their old order.
    let mut entries = Traces::find_labels(pdf, changes).catalog;
    let id = pdf.xref().root_id();
    let catalog = pdf.xref().get::<Dict<'_>>(id);
    if filled.changes_form() {
        let form = catalog.as_ref().and_then(|c| c.get::<Dict<'_>>(ACRO_FORM));
        let form = form.unwrap_or_default();
        entries.extend(filled.of_catalog());
        let value = filled.form(Value::with(&form, Entries::new()), &form);
        let id = catalog.as_ref().and_then(|c| c.get_ref(ACRO_FORM));
        match id.and_then(|id| Reference::to(id.into())) {
            Some(id) => tail.add(id, |out| value.write(out, &mut unchanged))?,
            None => {
                entries.insert(ACRO_FORM, Some(value));
            }
        }
    }
    if tail.places.is_empty() && entries.is_empty() {
        return Ok(Arc::clone(data));
    }
    entries.extend(signed::without_rights(pdf).map(|rights| (PERMS, rights)));
    if !entries.is_empty() {
        let (catalog, id) = catalog.zip(Reference::to(id)).ok_or(EditError::Damaged)?;
        let catalog = Value::with(&catalog, entries);
        tail.add(id, |out| catalog.write(out, &mut unchanged))?;
    }

    // Everything else in the trailer goes on, as the standard asks for. None of it is encrypted.
    let about_itself = [
        SIZE,
        PREV,
        XREF_STM,
        TYPE,
        W,
        INDEX,
        LENGTH,
        FILTER,
        DECODE_PARMS,
        ID,
    ];
    let mut entries = Vec::new();
    write::entries(
        &mut entries,
        &trailer,
        &about_itself,
        &mut Unchanged::default(),
    );
    entries.extend(b"/Prev");
    write::integer(&mut entries, newest.position as i64);
    if let Some(first) = id::first(&trailer) {
        let mut content = DefaultHasher::new();
        content.write(&tail.out);
        id::write(&mut entries, Some(&first), content);
    }
    let stream = match newest.form {
        Form::Table => None,
        Form::Stream => Some(tail.new_reference()?),
    };
    let Tail {
        mut out,
        places,
        highest,
        ..
    } = tail;
    xref::write(&mut out, data.len(), stream, places, highest + 1, &entries)
        .ok_or(EditError::TooLarge)?;
    if data.len() + out.len() > crate::MAX_LEN {
        return Err(EditError::TooLarge);
    }
    Ok(joined(data, &out))
}

/// Adds the annotations that are new or have been edited to `tail`, and returns the list of all that
/// the page has then, or `None` if none are left. The page has the number `id`, and some of its
/// fields can be objects of their own now.
fn annotations<'a>(
    tail: &mut Tail<'_>,
    pdf: &'a Pdf,
    change: &Page,
    id: Reference,
    filled: &Filled<'_>,
    unchanged: &mut Unchanged,
) -> Result<Option<Value<'a>>, EditError> {
    let page = &pdf.pages()[change.source];
    let old = List::of(page);
    let deleted = old.deleted(change);
    let mut edited = old.edited(change, page)?.into_iter().peekable();
    let mut list = Vec::new();
    for (index, Item { value, id, .. }) in old.0.into_iter().enumerate() {
        let successor = edited.next_if(|(edited, _)| *edited == index);
        if deleted.contains(&index) {
            continue;
        }
        let Some((_, successor)) = successor else {
            let moved = filled.moved.get(&(change.source, index));
            list.push(moved.map_or(Value::Old(value), |moved| Value::New(*moved)));
            continue;
        };
        let annotation = match id.and_then(Reference::to) {
            Some(id) => id,
            None => tail.new_reference()?,
        };
        let needs_stream = successor.drawing.is_some();
        let appearance = needs_stream.then(|| tail.new_reference()).transpose()?;
        let (value, drawing) = successor.into_value(appearance);
        tail.add(annotation, |out| value.write(out, unchanged))?;
        if let Some((drawing, appearance)) = drawing.zip(appearance) {
            tail.add_stream(appearance, &drawing.appearance, &drawing.content)?;
        }
        list.push(Value::New(annotation));
    }
    for annotation in &change.annotations {
        let drawing = Drawing::new(annotation, 1.0, page, change.quarter_turns)?;
        let (new, appearance) = (tail.new_reference()?, tail.new_reference()?);
        let value = drawing.annotation(annotation, page, id, appearance);
        tail.add(new, |out| value.write(out, unchanged))?;
        tail.add_stream(appearance, &drawing.appearance, &drawing.content)?;
        list.push(Value::New(new));
    }
    Ok((!list.is_empty()).then_some(Value::Array(list)))
}

/// What comes after the original.
struct Tail<'a> {
    original: &'a Original,
    newest: &'a Newest,
    out: Vec<u8>,
    places: BTreeMap<u32, Place>,
    /// The highest number of an object so far.
    highest: u32,
}

impl<'a> Tail<'a> {
    fn new(original: &'a Original, newest: &'a Newest) -> Self {
        let is_ended = original.data.ends_with(b"\n") || original.data.ends_with(b"\r");
        Self {
            original,
            newest,
            out: if is_ended { Vec::new() } else { b"\n".to_vec() },
            places: BTreeMap::new(),
            highest: newest.highest,
        }
    }

    /// Returns a reference that no object of the original has, and that nothing in it uses.
    fn new_reference(&mut self) -> Result<Reference, EditError> {
        let mut free = self.highest + 1..=HIGHEST_NUMBER;
        let next = free.find(|number| !self.newest.missing.contains(number));
        // Rewritten, the file starts to count anew.
        self.highest = next.ok_or(EditError::Damaged)?;
        Ok(Reference::first(self.highest))
    }

    /// Adds an object that is no stream, which replaces an older one with the same reference.
    fn add(
        &mut self,
        reference: Reference,
        body: impl FnOnce(&mut Vec<u8>),
    ) -> Result<(), EditError> {
        let Some(protection) = &self.original.protection else {
            return self.add_written(reference, body);
        };
        let mut open = Vec::new();
        body(&mut open);
        let body = protection.strings(reference, &open)?;
        self.add_written(reference, |out| out.extend(body))
    }

    /// Adds a stream with `entries` in its dictionary, which go without the length.
    fn add_stream(
        &mut self,
        reference: Reference,
        entries: &[u8],
        data: &[u8],
    ) -> Result<(), EditError> {
        let Some(protection) = &self.original.protection else {
            return self.add_written(reference, |out| write::stream(out, entries, data));
        };
        let entries = protection.strings(reference, entries)?;
        let data = protection.data(protection.key.streams(), reference, data)?;
        self.add_written(reference, |out| write::stream(out, &entries, &data))
    }

    /// Adds an object that is encrypted if it has to be.
    fn add_written(
        &mut self,
        reference: Reference,
        body: impl FnOnce(&mut Vec<u8>),
    ) -> Result<(), EditError> {
        let position = u32::try_from(self.original.data.len() + self.out.len());
        let place = Place::At {
            position: position.map_err(|_| EditError::TooLarge)?,
            generation: reference.generation,
        };
        self.places.insert(reference.number, place);
        write::indirect(&mut self.out, reference, body);
        Ok(())
    }
}

/// Joins the two parts of a file and copies each of them only once.
fn joined(before: &[u8], after: &[u8]) -> Arc<[u8]> {
    let mut file: Arc<[u8]> = std::iter::repeat_n(0, before.len() + after.len()).collect();
    let parts = Arc::get_mut(&mut file).expect("nobody else has it yet");
    let (first, second) = parts.split_at_mut(before.len());
    first.copy_from_slice(before);
    second.copy_from_slice(after);
    file
}
