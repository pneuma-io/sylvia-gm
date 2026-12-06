//! YAML events from libyaml (`libyaml-safer`), for the composer.
//!
//! libyaml reads YAML 1.1. Its scanner and parser give the events, and libyaml's own problem and
//! context texts make the errors: `ScannerError`, `ParserError`, and `ReaderError` for a
//! character YAML does not allow. Marks count lines and columns from 0 and bytes for `index`,
//! and carry no source snippet.

use super::error::{Mark, MarkedError, MarkedKind, YamlError};
use libyaml_safer::{ErrorKind, EventData, MappingStyle, Parser, ScalarStyle, SequenceStyle};
use std::io::Cursor;
use std::sync::Arc;

/// One parse event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EventKind {
    StreamStart,
    StreamEnd,
    DocumentStart {
        explicit: bool,
        /// `%YAML` major and minor, as written.
        version: Option<(String, String)>,
        /// `%TAG` handles and prefixes, in directive order.
        tags: Option<Vec<(String, String)>>,
    },
    DocumentEnd {
        explicit: bool,
    },
    Alias {
        anchor: String,
    },
    Scalar {
        anchor: Option<String>,
        tag: Option<String>,
        /// `(plain_implicit, quoted_implicit)`.
        implicit: (bool, bool),
        value: String,
        /// `None` for plain (and empty) scalars, else the quote or block indicator.
        style: Option<char>,
    },
    SequenceStart {
        anchor: Option<String>,
        tag: Option<String>,
        implicit: bool,
        /// `Some(true)` flow, `Some(false)` block, `None` an indentless sequence.
        flow_style: Option<bool>,
    },
    SequenceEnd,
    MappingStart {
        anchor: Option<String>,
        tag: Option<String>,
        implicit: bool,
        flow_style: Option<bool>,
    },
    MappingEnd,
}

/// An event with its marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Event {
    pub(crate) kind: EventKind,
    pub(crate) start_mark: Mark,
    pub(crate) end_mark: Mark,
}

/// The event stream of one text.
pub(crate) struct EventSource {
    parser: Parser<Cursor<Vec<u8>>>,
    name: Arc<str>,
    text: Arc<str>,
    peeked: Option<Event>,
    finished: bool,
    failed: Option<YamlError>,
}

impl EventSource {
    /// The events of `text`; marks name `stream_name`, or `<unicode string>`.
    pub(crate) fn new(text: &str, stream_name: Option<&str>) -> Self {
        let mut parser = Parser::new();
        parser.set_input(Cursor::new(text.as_bytes().to_vec()));
        Self {
            parser,
            name: Arc::from(stream_name.unwrap_or("<unicode string>")),
            text: Arc::from(text),
            peeked: None,
            finished: false,
            failed: None,
        }
    }

    pub(crate) fn peek_event(&mut self) -> Result<Option<&Event>, YamlError> {
        self.fill()?;
        Ok(self.peeked.as_ref())
    }

    pub(crate) fn get_event(&mut self) -> Result<Option<Event>, YamlError> {
        self.fill()?;
        Ok(self.peeked.take())
    }

    fn fill(&mut self) -> Result<(), YamlError> {
        if let Some(error) = &self.failed {
            return Err(error.clone());
        }
        if self.peeked.is_some() || self.finished {
            return Ok(());
        }
        match self.parser.parse() {
            Ok(event) => {
                if matches!(event.data, EventData::StreamEnd) {
                    self.finished = true;
                }
                self.peeked = Some(self.convert(event));
                Ok(())
            }
            Err(error) => {
                let error = self.error(&error);
                self.failed = Some(error.clone());
                Err(error)
            }
        }
    }

    fn mark(&self, mark: libyaml_safer::Mark) -> Mark {
        let number = |value: u64| usize::try_from(value).expect("a mark within the text");
        Mark {
            name: Arc::clone(&self.name),
            index: number(mark.index),
            line: number(mark.line),
            column: number(mark.column),
        }
    }

    fn convert(&self, event: libyaml_safer::Event) -> Event {
        let kind = match event.data {
            EventData::StreamStart { .. } => EventKind::StreamStart,
            EventData::StreamEnd => EventKind::StreamEnd,
            EventData::DocumentStart { version_directive, tag_directives, implicit } => {
                let tags = (!tag_directives.is_empty()).then(|| {
                    let mut out: Vec<(String, String)> = Vec::new();
                    for directive in tag_directives {
                        // A repeated handle keeps its first place and takes the last prefix.
                        match out.iter_mut().find(|(handle, _)| *handle == directive.handle) {
                            Some(slot) => slot.1 = directive.prefix,
                            None => out.push((directive.handle, directive.prefix)),
                        }
                    }
                    out
                });
                EventKind::DocumentStart {
                    explicit: !implicit,
                    version: version_directive
                        .map(|version| (version.major.to_string(), version.minor.to_string())),
                    tags,
                }
            }
            EventData::DocumentEnd { implicit } => EventKind::DocumentEnd { explicit: !implicit },
            EventData::Alias { anchor } => EventKind::Alias { anchor },
            EventData::Scalar { anchor, tag, value, plain_implicit, quoted_implicit, style } => {
                EventKind::Scalar {
                    anchor,
                    tag,
                    implicit: (plain_implicit, quoted_implicit),
                    value,
                    style: match style {
                        ScalarStyle::SingleQuoted => Some('\''),
                        ScalarStyle::DoubleQuoted => Some('"'),
                        ScalarStyle::Literal => Some('|'),
                        ScalarStyle::Folded => Some('>'),
                        _ => None,
                    },
                }
            }
            EventData::SequenceStart { anchor, tag, implicit, style } => EventKind::SequenceStart {
                anchor,
                tag,
                implicit,
                flow_style: Some(style == SequenceStyle::Flow),
            },
            EventData::SequenceEnd => EventKind::SequenceEnd,
            EventData::MappingStart { anchor, tag, implicit, style } => EventKind::MappingStart {
                anchor,
                tag,
                implicit,
                flow_style: Some(style == MappingStyle::Flow),
            },
            EventData::MappingEnd => EventKind::MappingEnd,
        };
        Event { kind, start_mark: self.mark(event.start_mark), end_mark: self.mark(event.end_mark) }
    }

    fn error(&self, error: &libyaml_safer::Error) -> YamlError {
        let kind = match error.kind() {
            ErrorKind::Scanner => MarkedKind::Scanner,
            ErrorKind::Parser => MarkedKind::Parser,
            ErrorKind::Composer => MarkedKind::Composer,
            ErrorKind::Reader => {
                // libyaml refuses the first character YAML does not allow: name it and its byte.
                let found = self.text.char_indices().find(|(_, character)| !printable(*character));
                let (position, character) =
                    found.map_or((0, 0), |(at, character)| (at, u32::from(character)));
                return YamlError::Reader {
                    name: Arc::clone(&self.name),
                    position,
                    character,
                    reason: error.problem(),
                };
            }
            _ => return YamlError::python("OSError", error.problem()),
        };
        YamlError::Marked(MarkedError::new(
            kind,
            error.context().map(str::to_owned),
            error.context_mark().map(|mark| self.mark(mark)),
            error.problem(),
            error.problem_mark().map(|mark| self.mark(mark)),
        ))
    }
}

/// YAML's printable characters (libyaml's `IS_PRINTABLE`): tab, line feed, carriage return, the
/// visible ASCII range, NEL, and from U+00A0 everything but the surrogates, U+FEFF, U+FFFE and
/// U+FFFF.
fn printable(character: char) -> bool {
    matches!(character,
        '\t' | '\n' | '\r' | '\u{20}'..='\u{7e}' | '\u{85}' | '\u{a0}'..='\u{d7ff}'
        | '\u{e000}'..='\u{fefe}' | '\u{ff00}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}
