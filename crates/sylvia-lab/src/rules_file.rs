//! A Ruleset's rules as the engine holds them after reading the YAML, written at build time so
//! the page doesn't read the YAML. The file names the exact package it was read from.
//!
//! Layout: the magic, the package's id, version and content SHA-256, the distinct texts, then the
//! Ruleset mapping, each value a tag byte followed by its content. Counts are LEB128.

use std::collections::HashMap;
use sylvia_base::yaml::Data;

const MAGIC: &[u8] = b"sylvia-rules-1\n";

/// What a rules file holds.
#[derive(Debug, PartialEq)]
pub struct Rules {
    pub package: (String, String, String),
    pub ruleset: Vec<(Data, Data)>,
}

mod tag {
    pub(super) const NONE: u8 = 0;
    pub(super) const FALSE: u8 = 1;
    pub(super) const TRUE: u8 = 2;
    pub(super) const INT: u8 = 3;
    pub(super) const FLOAT: u8 = 4;
    pub(super) const STR: u8 = 5;
    pub(super) const LIST: u8 = 6;
    pub(super) const DICT: u8 = 7;
    pub(super) const TUPLE: u8 = 8;
    pub(super) const SET: u8 = 9;
}

/// The file for `rules`, or what in the rules it can't hold.
pub fn write(rules: &Rules) -> Result<Vec<u8>, String> {
    let mut writer = Writer { texts: HashMap::new(), order: Vec::new(), body: Vec::new() };
    writer.pairs(&rules.ruleset)?;
    let mut file = MAGIC.to_vec();
    for text in [&rules.package.0, &rules.package.1, &rules.package.2] {
        text_to(&mut file, text);
    }
    count_to(&mut file, writer.order.len() as u64);
    for text in &writer.order {
        text_to(&mut file, text);
    }
    file.extend_from_slice(&writer.body);
    Ok(file)
}

fn count_to(out: &mut Vec<u8>, mut count: u64) {
    while count >= 0x80 {
        out.push(count as u8 | 0x80);
        count >>= 7;
    }
    out.push(count as u8);
}

fn text_to(out: &mut Vec<u8>, text: &str) {
    count_to(out, text.len() as u64);
    out.extend_from_slice(text.as_bytes());
}

struct Writer<'d> {
    texts: HashMap<&'d str, u64>,
    order: Vec<&'d str>,
    body: Vec<u8>,
}

impl<'d> Writer<'d> {
    fn pairs(&mut self, pairs: &'d [(Data, Data)]) -> Result<(), String> {
        count_to(&mut self.body, pairs.len() as u64);
        for (key, value) in pairs {
            self.value(key)?;
            self.value(value)?;
        }
        Ok(())
    }

    fn items(&mut self, tag: u8, items: &'d [Data]) -> Result<(), String> {
        self.body.push(tag);
        count_to(&mut self.body, items.len() as u64);
        items.iter().try_for_each(|item| self.value(item))
    }

    fn value(&mut self, value: &'d Data) -> Result<(), String> {
        match value {
            Data::None => self.body.push(tag::NONE),
            Data::Bool(false) => self.body.push(tag::FALSE),
            Data::Bool(true) => self.body.push(tag::TRUE),
            Data::Int(number) => {
                self.body.push(tag::INT);
                count_to(&mut self.body, ((number << 1) ^ (number >> 63)) as u64);
            }
            Data::Float(number) => {
                self.body.push(tag::FLOAT);
                self.body.extend_from_slice(&number.to_bits().to_le_bytes());
            }
            Data::Str(text) => {
                let next = self.order.len() as u64;
                let index = *self.texts.entry(text).or_insert(next);
                if index == next {
                    self.order.push(text);
                }
                self.body.push(tag::STR);
                count_to(&mut self.body, index);
            }
            Data::List(items) => self.items(tag::LIST, items)?,
            Data::Tuple(items) => self.items(tag::TUPLE, items)?,
            Data::Set(items) => self.items(tag::SET, items)?,
            Data::Dict(pairs) => {
                self.body.push(tag::DICT);
                self.pairs(pairs)?;
            }
            Data::Bytes(_) | Data::Date(_) | Data::DateTime(_) => {
                return Err(format!("a rules file can't hold {value:?}"))
            }
        }
        Ok(())
    }
}

/// The rules in `file`, or why it isn't a rules file.
pub fn read(file: &[u8]) -> Result<Rules, String> {
    let rest = file.strip_prefix(MAGIC).ok_or("not a rules file of this version")?;
    let mut reader = Reader { rest, texts: Vec::new() };
    let package = (reader.text()?.to_owned(), reader.text()?.to_owned(), reader.text()?.to_owned());
    let texts = reader.count()?;
    for _ in 0..texts {
        let text = reader.text()?;
        reader.texts.push(text);
    }
    let ruleset = reader.pairs()?;
    if !reader.rest.is_empty() {
        return Err("the rules file goes on after its rules".into());
    }
    Ok(Rules { package, ruleset })
}

struct Reader<'f> {
    rest: &'f [u8],
    texts: Vec<&'f str>,
}

impl<'f> Reader<'f> {
    fn take(&mut self, length: usize) -> Result<&'f [u8], String> {
        let (taken, rest) = self.rest.split_at_checked(length).ok_or("the rules file is cut short")?;
        self.rest = rest;
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn number(&mut self) -> Result<u64, String> {
        let mut number = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Ok(number);
            }
        }
        Err("a count in the rules file is too long".into())
    }

    /// A count of things that follow, each at least one byte, so a damaged count can't reserve
    /// more than the file holds.
    fn count(&mut self) -> Result<usize, String> {
        let count = usize::try_from(self.number()?).unwrap_or(usize::MAX);
        if count > self.rest.len() {
            return Err("the rules file is cut short".into());
        }
        Ok(count)
    }

    fn text(&mut self) -> Result<&'f str, String> {
        let length = self.count()?;
        std::str::from_utf8(self.take(length)?).map_err(|error| error.to_string())
    }

    fn pairs(&mut self) -> Result<Vec<(Data, Data)>, String> {
        let count = self.count()?;
        let mut pairs = Vec::with_capacity(count);
        for _ in 0..count {
            pairs.push((self.value()?, self.value()?));
        }
        Ok(pairs)
    }

    fn items(&mut self) -> Result<Vec<Data>, String> {
        let count = self.count()?;
        let mut items = Vec::with_capacity(count);
        for _ in 0..count {
            items.push(self.value()?);
        }
        Ok(items)
    }

    fn value(&mut self) -> Result<Data, String> {
        Ok(match self.byte()? {
            tag::NONE => Data::None,
            tag::FALSE => Data::Bool(false),
            tag::TRUE => Data::Bool(true),
            tag::INT => {
                let number = self.number()?;
                Data::Int((number >> 1) as i64 ^ -((number & 1) as i64))
            }
            tag::FLOAT => {
                let bits = self.take(8)?.try_into().expect("eight bytes");
                Data::Float(f64::from_bits(u64::from_le_bytes(bits)))
            }
            tag::STR => {
                let index = self.number()? as usize;
                Data::Str((*self.texts.get(index).ok_or("a text the rules file doesn't hold")?).to_owned())
            }
            tag::LIST => Data::List(self.items()?),
            tag::TUPLE => Data::Tuple(self.items()?),
            tag::SET => Data::Set(self.items()?),
            tag::DICT => Data::Dict(self.pairs()?),
            other => return Err(format!("a value kind the rules file can't have: {other}")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Rules {
        let text = |text: &str| Data::Str(text.into());
        let numbers = [0, 1, -1, 63, 64, -64, -65, i64::MAX, i64::MIN].map(Data::Int).to_vec();
        Rules {
            package: ("package".into(), "1.2.3".into(), "ab".into()),
            ruleset: vec![
                (text("numbers"), Data::List(numbers)),
                (Data::Int(4), Data::Tuple(vec![Data::Float(0.1), Data::Float(-0.0), Data::None])),
                (text("twice"), Data::List(vec![text("twice"), text(""), text("caf\u{e9}")])),
                (Data::Bool(true), Data::Dict(vec![(Data::None, Data::Set(vec![Data::Bool(false)]))])),
            ],
        }
    }

    #[test]
    fn rules_come_back_as_they_were_written() {
        let rules = sample();
        assert_eq!(read(&write(&rules).unwrap()).unwrap(), rules);
    }

    #[test]
    fn a_damaged_file_is_refused_and_never_panics() {
        let file = write(&sample()).unwrap();
        for length in 0..file.len() {
            assert!(read(&file[..length]).is_err(), "cut at {length}");
        }
        let mut longer = file.clone();
        longer.push(0);
        assert!(read(&longer).is_err());
        for at in 0..file.len() {
            for value in [0, 0x7f, 0xff] {
                let mut damaged = file.clone();
                damaged[at] = value;
                let _ = read(&damaged);
            }
        }
    }
}
