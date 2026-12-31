//! The pages of the opened file and how they get into the new one.

use std::collections::HashSet;

use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{
    ANNOTS, CROP_BOX, KIDS, MEDIA_BOX, PAGE, PAGES, PARENT, RESOURCES, ROTATE, TYPE,
};
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Rect};
use hayro_syntax::page;

use crate::traces::Entries;
use crate::value::Value;
use crate::write::{self, Reference, References};
use crate::{Changes, EditError, Page};

/// What a page takes from the tree above it if it has none of its own.
const INHERITED: [&[u8]; 4] = [RESOURCES, MEDIA_BOX, CROP_BOX, ROTATE];

/// Checks that `changes` fit a file with `page_count` pages.
pub fn check(changes: &Changes, page_count: usize) -> Result<(), EditError> {
    let mut seen = HashSet::new();
    if changes.pages.is_empty() {
        return Err(EditError::InvalidChanges("a file without pages"));
    }
    for page in &changes.pages {
        if page.source >= page_count {
            return Err(EditError::InvalidChanges("a page that does not exist"));
        }
        if !seen.insert(page.source) {
            return Err(EditError::InvalidChanges("the same page twice"));
        }
    }
    Ok(())
}

/// Returns the object that is the page `page`, or `None` if it is only a part of another one.
pub fn own_id(pdf: &Pdf, page: &page::Page<'_>) -> Option<ObjectIdentifier> {
    // Of a dictionary inside another object, hayro tells the number of that object.
    let id = page.raw().obj_id()?;
    // In damaged files it can also be a stream, which must not be replaced.
    let Some(Object::Dict(object)) = pdf.xref().get::<Object<'_>>(id) else {
        return None;
    };
    std::ptr::eq(object.data(), page.raw().data()).then_some(id)
}

/// Returns the reference to the root of the page tree.
pub fn tree_id(pdf: &Pdf) -> Option<ObjectIdentifier> {
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id())?;
    Some(catalog.get_ref(PAGES)?.into())
}

/// The nodes of the page tree from which a page inherits each of [`INHERITED`].
#[derive(Clone, Default)]
pub struct Heritage<'a>([Option<Dict<'a>>; 4]);

impl<'a> Heritage<'a> {
    /// Finds the heritage of all pages, in the order of the pages.
    ///
    /// # Errors
    ///
    /// Returns [`EditError::NoPageTree`] if hayro had to guess what the pages are, and has taken
    /// something for a page that is none.
    pub fn of_all(pdf: &'a Pdf) -> Result<Vec<Self>, EditError> {
        let pages = pdf.pages();
        let found = Self::walk(pdf).unwrap_or_default();
        let is_same = |((dict, _), page): (&(Dict<'_>, Self), &page::Page<'_>)| {
            std::ptr::eq(dict.data(), page.raw().data())
        };
        if found.len() == pages.len() && found.iter().zip(pages.iter()).all(is_same) {
            return Ok(found.into_iter().map(|(_, heritage)| heritage).collect());
        }
        // Without a tree, hayro takes everything for a page that has contents, such as notes.
        let is_page =
            |page: &page::Page<'_>| page.raw().get::<Name<'_>>(TYPE).as_deref() == Some(PAGE);
        if pages.iter().all(is_page) {
            Ok(vec![Self::default(); pages.len()])
        } else {
            Err(EditError::NoPageTree)
        }
    }

    /// Walks through the page tree the way hayro does.
    fn walk(pdf: &'a Pdf) -> Option<Vec<(Dict<'a>, Self)>> {
        let root = tree_id(pdf)?;
        let node = pdf.xref().get::<Dict<'_>>(root)?;
        let mut pages = Vec::new();
        let mut seen = HashSet::from([root]);
        let heritage = Self::default().below(&node);
        let mut open = vec![(node.get::<Array<'_>>(KIDS)?.raw_iter(), heritage)];
        while let Some((kids, heritage)) = open.last_mut() {
            let kid = match kids.next() {
                Some(MaybeRef::Ref(id)) if !seen.insert(id.into()) => continue,
                Some(MaybeRef::Ref(id)) => pdf.xref().get::<Dict<'_>>(id.into()),
                Some(MaybeRef::NotRef(object)) => object.into_dict(),
                None => {
                    open.pop();
                    continue;
                }
            };
            let Some(kid) = kid else {
                continue;
            };
            if kid.get::<Name<'_>>(TYPE).as_deref() != Some(PAGES) {
                pages.push((kid, heritage.clone()));
            } else if let Some(kids) = kid.get::<Array<'_>>(KIDS) {
                let heritage = heritage.below(&kid);
                open.push((kids.raw_iter(), heritage));
            }
        }
        Some(pages)
    }

    /// Returns what the kids of `node` inherit, if `node` itself inherits this.
    fn below(&self, node: &Dict<'a>) -> Self {
        let mut heritage = self.clone();
        for (key, from) in INHERITED.iter().zip(&mut heritage.0) {
            if has_own(node, key) {
                *from = Some(node.clone());
            }
        }
        heritage
    }

    /// Returns the resources that a page inherits.
    pub fn resources(&self) -> Option<MaybeRef<Object<'a>>> {
        self.0[0].as_ref()?.get_raw(RESOURCES)
    }

    /// Returns the entries that `page` does not have itself.
    fn missing_in<'s>(
        &'s self,
        page: &'s Dict<'_>,
    ) -> impl Iterator<Item = (&'static [u8], MaybeRef<Object<'a>>)> + 's {
        let missing = INHERITED.iter().zip(&self.0);
        let missing = missing.filter(|(key, _)| !has_own(page, key));
        missing.filter_map(|(key, from)| Some((*key, from.as_ref()?.get_raw(key)?)))
    }
}

/// Returns whether `dict` has a usable value of its own for one of [`INHERITED`].
fn has_own(dict: &Dict<'_>, key: &[u8]) -> bool {
    match key {
        RESOURCES => dict.get::<Dict<'_>>(key).is_some(),
        ROTATE => dict.get::<i32>(key).is_some(),
        _ => dict.get::<Rect>(key).is_some(),
    }
}

/// The new place of a page in the page tree.
pub struct Position<'a> {
    /// The root of the tree, which has all pages directly below it.
    pub tree: Reference,
    /// From the old tree.
    pub heritage: &'a Heritage<'a>,
}

impl Position<'_> {
    /// Returns whether the page is already directly below the root and inherits nothing.
    pub fn is_the_old_one(&self, page: &Dict<'_>) -> bool {
        let parent = page.get_ref(PARENT).map(ObjectIdentifier::from);
        parent.and_then(Reference::to) == Some(self.tree)
            && self.heritage.missing_in(page).next().is_none()
    }
}

/// Writes the dictionary of a page with its changes; `annotations` are the new ones, and
/// `entries` are different from those of the page.
///
/// Without a `position`, the page stays where it is in the tree.
pub fn write(
    out: &mut Vec<u8>,
    page: &page::Page<'_>,
    change: &Page,
    annotations: &[Reference],
    position: Option<&Position<'_>>,
    entries: &Entries<'_>,
    references: &mut impl References,
) {
    let dict = page.raw();
    let missing: Vec<_> = position.map_or_else(Vec::new, |position| {
        let missing = position.heritage.missing_in(dict);
        missing
            .filter(|(key, _)| !entries.contains_key(key))
            .collect()
    });
    let turns = i64::from(change.quarter_turns % 4);

    // Whatever is written below replaces the entry of the page.
    let mut except: Vec<&[u8]> = missing.iter().map(|(key, _)| *key).collect();
    except.extend(entries.keys());
    if turns != 0 {
        except.push(ROTATE);
    }
    if !annotations.is_empty() {
        except.push(ANNOTS);
    }
    if position.is_some() {
        except.extend([TYPE, PARENT]);
    }

    out.extend(b"<<");
    if let Some(position) = position {
        out.extend(b"/Type/Page/Parent");
        write::reference(out, position.tree);
    }
    write::entries(out, dict, &except, references);
    let mut changed: Vec<_> = entries.iter().collect();
    // The same changes always have to give the same file.
    changed.sort_unstable_by_key(|(key, _)| **key);
    for (key, value) in changed {
        let is_written_below = *key == ANNOTS && !annotations.is_empty();
        if let Some(value) = value.as_ref().filter(|_| !is_written_below) {
            write::name(out, key);
            value.write(out, references);
        }
    }
    for (key, value) in &missing {
        if turns == 0 || *key != ROTATE {
            write::name(out, key);
            write::value(out, value, references);
        }
    }
    if turns != 0 {
        let degrees = match page.rotation() {
            page::Rotation::None => 0,
            page::Rotation::Horizontal => 90,
            page::Rotation::Flipped => 180,
            page::Rotation::FlippedHorizontal => 270,
        };
        out.extend(b"/Rotate");
        write::integer(out, (degrees + 90 * turns) % 360);
    }
    if !annotations.is_empty() {
        out.extend(b"/Annots[");
        match entries.get(ANNOTS) {
            Some(Some(Value::Array(left))) => {
                left.iter().for_each(|item| item.write(out, references));
            }
            _ => {
                for item in dict
                    .get::<Array<'_>>(ANNOTS)
                    .iter()
                    .flat_map(Array::raw_iter)
                {
                    write::value(out, &item, references);
                }
            }
        }
        for new in annotations {
            write::reference(out, *new);
        }
        out.push(b']');
    }
    out.extend(b">>");
}

/// Writes the root of a page tree that has all `pages` directly below it.
pub fn write_tree(out: &mut Vec<u8>, pages: &[Reference]) {
    out.extend(b"<</Type/Pages/Count");
    write::integer(out, pages.len() as i64);
    out.extend(b"/Kids[");
    for page in pages {
        write::reference(out, *page);
    }
    out.extend(b"]>>");
}
