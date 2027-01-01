//! Values that differ from those in the opened file, or are made of parts of it.

use hayro_syntax::object::{Dict, MaybeRef, Object, ObjectIdentifier};

use crate::traces::Entries;
use crate::write::{self, Reference, References};

/// A value in the new file.
pub enum Value<'a> {
    /// As the opened file has it.
    Old(MaybeRef<Object<'a>>),
    /// An object of the opened file, wherever that is in the new one.
    Reference(ObjectIdentifier),
    /// An object that only the new file has.
    New(Reference),
    Integer(i64),
    /// A number of our own, see [`write::decimal`].
    Decimal(f64),
    Name(Vec<u8>),
    String(Vec<u8>),
    Array(Vec<Value<'a>>),
    Dict(Vec<(Vec<u8>, Value<'a>)>),
    /// One that has been written already.
    Written(Vec<u8>),
    /// Data that are not packed. It can only be an object of its own.
    Stream {
        entries: Box<Value<'a>>,
        data: Vec<u8>,
    },
}

impl<'a> Value<'a> {
    /// Returns `dict` with other `entries`. Those without a value go.
    pub fn with(dict: &Dict<'a>, entries: Entries<'a>) -> Self {
        let old = dict.entries();
        let old = old.map(|(key, value)| (key.as_ref().to_vec(), Value::Old(value)));
        Self::Dict(old.collect()).amended(entries)
    }

    /// Returns a dictionary with other `entries`, like [`with`](Self::with). Everything else stays as
    /// it is.
    pub fn amended(self, mut entries: Entries<'a>) -> Self {
        let Self::Dict(old) = self else { return self };
        let mut all = Vec::with_capacity(old.len() + entries.len());
        for (key, value) in old {
            match entries.remove(key.as_slice()) {
                Some(Some(value)) => all.push((key, value)),
                Some(None) => {}
                None => all.push((key, value)),
            }
        }
        let mut new: Vec<_> = entries.into_iter().collect();
        // The same changes always have to give the same file.
        new.sort_unstable_by_key(|(key, _)| *key);
        let new = new.into_iter();
        all.extend(new.filter_map(|(key, value)| Some((key.to_vec(), value?))));
        Self::Dict(all)
    }

    /// Writes the value; of a stream, only the entries.
    pub fn write(&self, out: &mut Vec<u8>, references: &mut impl References) {
        match self {
            Self::Old(value) => write::value(out, value, references),
            Self::Reference(id) => {
                let id = MaybeRef::Ref((*id).into());
                write::value(out, &id, references);
            }
            Self::New(reference) => write::reference(out, *reference),
            Self::Integer(number) => write::integer(out, *number),
            Self::Decimal(number) => write::decimal(out, *number),
            Self::Name(name) => write::name(out, name),
            Self::String(text) => write::string(out, text),
            Self::Array(items) => {
                out.push(b'[');
                items.iter().for_each(|item| item.write(out, references));
                out.push(b']');
            }
            Self::Dict(_) => {
                out.extend(b"<<");
                self.write_entries(out, references);
                out.extend(b">>");
            }
            Self::Stream { entries, .. } => entries.write_entries(out, references),
            Self::Written(value) => write::written(out, value),
        }
    }

    /// Takes an entry out of a dictionary.
    pub fn take(&mut self, key: &[u8]) -> Option<Self> {
        let Self::Dict(entries) = self else {
            return None;
        };
        let place = entries.iter().position(|(other, _)| other == key)?;
        Some(entries.remove(place).1)
    }

    /// Writes the entries of a dictionary, without what is around them.
    pub fn write_entries(&self, out: &mut Vec<u8>, references: &mut impl References) {
        if let Self::Dict(entries) = self {
            for (key, value) in entries {
                write::name(out, key);
                value.write(out, references);
            }
        }
    }
}
