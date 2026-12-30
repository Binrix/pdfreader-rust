//! Cross-references: the lists that tell where the objects of a file are.
//!
//! hayro reads them to find objects, but keeps to itself what they look like and whether it had
//! to repair them. Whoever appends to a file has to know both. So they are read here once more,
//! and more strictly: what is in doubt counts as damaged, and then nothing is appended.

use std::collections::{BTreeMap, HashSet};

use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{ENCRYPT, INDEX, PREV, ROOT, SIZE, W, XREF_STM};
use hayro_syntax::object::{Array, Dict, FromBytes, Object, ObjectIdentifier, Stream};
use miniz_oxide::deflate::compress_to_vec_zlib;

use crate::write::{self, Reference};
use crate::{is_pdf_whitespace, missing, parse_startxref};

/// The highest number of an object that Acrobat takes. In a file, it is a sign of damage.
pub const HIGHEST_NUMBER: u32 = 8_388_607;
/// How many sections of cross-references hayro follows.
const MAX_SECTIONS: usize = 256;
/// Bytes of an entry in a table.
const ENTRY_LEN: usize = 20;
/// Bytes of an entry in a stream: its kind, a position or number, and a generation or index.
const PACKED_ENTRY: [u32; 3] = [1, 4, 2];
const PACKED_ENTRY_LEN: usize = 7;
/// Bytes of entries from which on packing them saves something.
const PACK_FROM: usize = 200;
/// How hard to pack, out of 10. More takes much longer and hardly saves anything.
pub const PACKING: u8 = 6;

/// The two forms of cross-references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Readable text, as in every file up to PDF 1.4.
    Table,
    /// A packed stream, which can also list objects that are packed themselves.
    Stream,
}

/// The newest cross-references of a file and what is known from all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    pub form: Form,
    /// Where they start, as `startxref` says it.
    pub position: usize,
    /// Where their trailer starts.
    trailer: usize,
    /// The highest number of an object. `/Size` alone does not tell, some files have it too small.
    pub highest: u32,
    /// Higher numbers that the file uses for objects that it does not have.
    pub missing: HashSet<u32>,
    /// Whether any of them say that the file is encrypted, not only the newest ones.
    pub is_encrypted: bool,
    /// Whether they lead to all older ones, and not in a circle.
    is_complete: bool,
}

impl Newest {
    /// Reads all cross-references of the file that hayro has opened as `pdf`, or returns `None`
    /// if any of them are damaged.
    pub fn read(data: &[u8], pdf: &Pdf) -> Option<Self> {
        let mut newest = Self::read_all(data)?;
        // hayro may have found another way into the file.
        let trailer = newest.trailer(data)?;
        let root = trailer.get_ref(ROOT)?;
        if ObjectIdentifier::from(root) != pdf.xref().root_id() {
            return None;
        }
        if !newest.is_complete {
            // Older objects are only known to hayro then, which has searched the file for them.
            let numbers = pdf.objects().into_iter().filter_map(|object| match object {
                Object::Dict(dict) => dict.obj_id(),
                Object::Stream(stream) => Some(stream.obj_id()),
                _ => None,
            });
            newest.highest = numbers
                .map(|id| id.obj_number)
                .fold(newest.highest, u32::max);
        }
        if newest.highest >= HIGHEST_NUMBER {
            return None;
        }
        newest.missing = missing::above(newest.highest, pdf, &trailer);
        Some(newest)
    }

    fn read_all(data: &[u8]) -> Option<Self> {
        // hayro looks for it in the whole file, too.
        let position = parse_startxref(data, data.len()).ok()?;
        let first = Section::read(data, position)?;
        let mut newest = Self {
            form: first.form,
            position,
            trailer: first.trailer_position,
            highest: 0,
            missing: HashSet::new(),
            is_encrypted: false,
            is_complete: true,
        };
        let mut seen = HashSet::from([position]);
        let mut todo = vec![first];
        while let Some(section) = todo.pop() {
            newest.highest = newest.highest.max(section.highest);
            newest.is_encrypted |= section.trailer.contains_key(ENCRYPT);
            for key in [PREV, XREF_STM] {
                if !section.trailer.contains_key(key) {
                    continue;
                }
                let older = usize::try_from(section.trailer.get::<i32>(key)?).ok()?;
                if !seen.insert(older) {
                    newest.is_complete = false;
                } else if seen.len() > MAX_SECTIONS {
                    return None;
                } else {
                    todo.push(Section::read(data, older)?);
                }
            }
        }
        Some(newest)
    }

    /// Returns the trailer, given the file that these cross-references are from.
    pub fn trailer<'a>(&self, data: &'a [u8]) -> Option<Dict<'a>> {
        Dict::from_bytes(data.get(self.trailer..)?)
    }
}

/// One of the lists that each version of a file adds.
struct Section<'a> {
    form: Form,
    trailer: Dict<'a>,
    trailer_position: usize,
    highest: u32,
}

impl<'a> Section<'a> {
    fn read(data: &'a [u8], position: usize) -> Option<Self> {
        let mut text = Text { data, position };
        text.skip_space();
        if text.skip(b"xref") {
            Self::read_table(text)
        } else {
            Self::read_stream(text)
        }
    }

    fn read_table(mut text: Text<'a>) -> Option<Self> {
        let mut highest = 0;
        text.skip_space();
        while !text.skip(b"trailer") {
            let first = text.number()?;
            text.skip_space();
            let count = text.number()?;
            text.skip_space();
            for number in first..first.checked_add(count)? {
                let entry = text.data.get(text.position..)?.get(..ENTRY_LEN)?;
                text.position += ENTRY_LEN;
                let (position, generation) = (digits(&entry[..10])?, digits(&entry[11..16])?);
                if entry[17] == b'n' {
                    is_object_at(text.data, position as usize, number, generation).then_some(())?;
                }
                highest = highest.max(number);
            }
            text.skip_space();
        }
        text.skip_space();
        let trailer = Dict::from_bytes(text.rest())?;
        // If it is missing, the entries have to do.
        let size = trailer.get::<u32>(SIZE).unwrap_or(0);
        Some(Self {
            form: Form::Table,
            trailer,
            trailer_position: text.position,
            highest: highest.max(size.saturating_sub(1)),
        })
    }

    fn read_stream(mut text: Text<'a>) -> Option<Self> {
        text.object_header()?;
        text.skip_space();
        let stream = Stream::from_bytes(text.rest())?;
        let trailer = stream.dict().clone();
        let size = trailer.get::<u32>(SIZE)?;
        let widths = trailer.get::<[u8; 3]>(W)?.map(usize::from);
        // hayro does without anything else, and nobody writes it.
        let is_usual = matches!(widths, [0 | 1, 1..=4 | 8, 0..=4 | 8]);
        let entries = stream.decoded_data().ok()?;
        let mut entries = entries.chunks_exact(is_usual.then(|| widths.iter().sum())?);
        let runs: Vec<(u32, u32)> = match trailer.get::<Array<'_>>(INDEX) {
            Some(index) => index.iter::<(u32, u32)>().collect(),
            None => vec![(0, size)],
        };
        let mut highest = size.saturating_sub(1);
        for (first, count) in runs {
            for number in first..first.checked_add(count)? {
                let entry = entries.next()?;
                let (kind, rest) = entry.split_at(widths[0]);
                let (position, generation) = rest.split_at(widths[1]);
                // The kind may be left out if all objects are of the usual one.
                if kind.first().is_none_or(|kind| *kind == 1) {
                    let position = usize::try_from(big_endian(position)).ok()?;
                    let generation = u32::try_from(big_endian(generation)).ok()?;
                    is_object_at(text.data, position, number, generation).then_some(())?;
                }
                highest = highest.max(number);
            }
        }
        Some(Self {
            form: Form::Stream,
            trailer,
            trailer_position: text.position,
            highest,
        })
    }
}

/// A place in the file from which on to read.
#[derive(Clone, Copy)]
struct Text<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Text<'a> {
    fn rest(&self) -> &'a [u8] {
        self.data.get(self.position..).unwrap_or_default()
    }

    fn skip_space(&mut self) {
        let is_space = |byte: &&u8| is_pdf_whitespace(**byte);
        self.position += self.rest().iter().take_while(is_space).count();
    }

    /// Skips `word` and returns `true`, or stays here if there is something else.
    fn skip(&mut self, word: &[u8]) -> bool {
        let is_here = self.rest().starts_with(word);
        if is_here {
            self.position += word.len();
        }
        is_here
    }

    fn number(&mut self) -> Option<u32> {
        let rest = self.rest();
        let len = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        self.position += len;
        digits(&rest[..len])
    }

    /// Reads the number and generation in front of an object.
    fn object_header(&mut self) -> Option<(u32, u32)> {
        let number = self.number()?;
        self.skip_space();
        let generation = self.number()?;
        self.skip_space();
        self.skip(b"obj").then_some((number, generation))
    }
}

fn digits(text: &[u8]) -> Option<u32> {
    // Unlike `parse`, this does without a sign.
    text.iter().all(u8::is_ascii_digit).then_some(())?;
    std::str::from_utf8(text).ok()?.parse().ok()
}

fn big_endian(bytes: &[u8]) -> u64 {
    let add = |sum: u64, byte: &u8| sum << 8 | u64::from(*byte);
    bytes.iter().fold(0, add)
}

fn is_object_at(data: &[u8], position: usize, number: u32, generation: u32) -> bool {
    let mut text = Text { data, position };
    // Some programs count from the end of the line before.
    text.skip_space();
    text.object_header() == Some((number, generation))
}

/// Where the cross-references lead for an object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// To a position in the file, for an object with this generation.
    At { position: u32, generation: u16 },
    /// Into the stream with the number `stream`, where the object is the one at `index`.
    Packed { stream: u32, index: u16 },
    /// Nowhere, which every complete list has to say about the number 0.
    Free,
}

/// Writes cross-references as the last part of a file, `out.len() + before` bytes into it.
///
/// They become the stream with the reference `stream`, or a table if there is none. `trailer` are
/// the entries of the trailer besides those about the cross-references themselves, and `size` is
/// the highest number of an object plus one, with that of the stream.
pub fn write(
    out: &mut Vec<u8>,
    before: usize,
    stream: Option<Reference>,
    mut places: BTreeMap<u32, Place>,
    size: u32,
    trailer: &[u8],
) -> Option<()> {
    let position = u32::try_from(before + out.len()).ok()?;
    if let Some(Reference { number, generation }) = stream {
        let this = Place::At {
            position,
            generation,
        };
        places.insert(number, this);
    }
    let runs = runs(&places);
    let mut entries = trailer.to_vec();
    entries.extend(b"/Size");
    write::integer(&mut entries, size);
    match stream {
        None => {
            out.extend(b"xref\n");
            for run in runs {
                out.extend(format!("{} {}\n", run[0].0, run.len()).as_bytes());
                for (_, place) in run {
                    let Place::At {
                        position,
                        generation,
                    } = place
                    else {
                        unreachable!("a table only lists what has been appended");
                    };
                    out.extend(format!("{position:010} {generation:05} n\r\n").as_bytes());
                }
            }
            out.extend(b"trailer\n<<");
            out.extend(entries);
            out.extend(b">>\n");
        }
        Some(this) => {
            entries.extend(b"/Type/XRef/W[");
            for width in PACKED_ENTRY {
                write::integer(&mut entries, width);
            }
            entries.extend(b"]/Index[");
            for run in &runs {
                write::integer(&mut entries, run[0].0);
                write::integer(&mut entries, run.len() as u32);
            }
            entries.push(b']');
            let mut data = packed(&places);
            if data.len() >= PACK_FROM {
                data = compress_to_vec_zlib(&differences(&data), PACKING);
                let columns = format!("/Columns {PACKED_ENTRY_LEN}/Predictor 12");
                let filter = format!("/Filter/FlateDecode/DecodeParms<<{columns}>>");
                entries.extend(filter.as_bytes());
            }
            write::indirect(out, this, |out| write::stream(out, &entries, &data));
        }
    }
    out.extend(format!("startxref\n{position}\n%%EOF\n").as_bytes());
    Some(())
}

/// Returns the objects in groups with numbers that follow each other.
fn runs(places: &BTreeMap<u32, Place>) -> Vec<Vec<(u32, Place)>> {
    let mut runs: Vec<Vec<(u32, Place)>> = Vec::new();
    for (&number, &place) in places {
        match runs.last_mut() {
            Some(run) if run[0].0 + run.len() as u32 == number => run.push((number, place)),
            _ => runs.push(vec![(number, place)]),
        }
    }
    runs
}

/// Writes entries the way a stream lists them.
fn packed(places: &BTreeMap<u32, Place>) -> Vec<u8> {
    let mut data = Vec::with_capacity(places.len() * PACKED_ENTRY_LEN);
    for place in places.values() {
        let (kind, first, second) = match *place {
            Place::At {
                position,
                generation,
            } => (1, position, generation),
            Place::Packed { stream, index } => (2, stream, index),
            Place::Free => (0, 0, u16::MAX),
        };
        data.push(kind);
        data.extend(first.to_be_bytes());
        data.extend(second.to_be_bytes());
    }
    data
}

/// Replaces each entry by its difference to the one before, which packs much better.
///
/// PDF has this from PNG, where it is called the filter "up", number 2.
fn differences(entries: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(entries.len() + entries.len() / PACKED_ENTRY_LEN);
    let mut before = &[0; PACKED_ENTRY_LEN];
    for entry in entries.as_chunks().0 {
        out.push(2);
        out.extend(entry.iter().zip(before).map(|(a, b)| a.wrapping_sub(*b)));
        before = entry;
    }
    out
}
