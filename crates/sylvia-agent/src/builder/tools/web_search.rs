//! `web_search`'s reading of a result page (`tools/_builder_handlers.py`): `_SearchResultParser`
//! over Python 3.12's `html.parser.HTMLParser` (with `convert_charrefs=True`, fed the page once
//! and never closed) in the tokenizer each platform's 0.4.1 owner shipped ([`Tokenizer`]), `html.unescape` over the exported HTML5 tables (`html_entities.json`, from
//! `generate_html_entities.py`), and `_search_result_url` with the parts of `urllib.parse` it
//! reaches (`urlparse(...).query` and `parse_qs`).
//!
//! Python's `re` reads `\s` as `str.isspace()`, which is wider than Unicode `White_Space`
//! (it has U+001C to U+001F), so every pattern here spells that class out. A parse that Python
//! ends with an exception (`_markupbase`'s `AssertionError`s, `urlsplit`'s `ValueError`s)
//! answers that exception's text, which the tool raises.

use fancy_regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use sylvia_base::pystr::{is_space, repr, strip};
use sylvia_base::{pyjson, Json, JsonMap};

/// `html.entities.html5`, `html._invalid_charrefs` and `html._invalid_codepoints`.
struct Entities {
    html5: HashMap<String, String>,
    invalid_charrefs: HashMap<u32, String>,
    invalid_codepoints: HashSet<u32>,
}

fn entities() -> &'static Entities {
    static TABLES: OnceLock<Entities> = OnceLock::new();
    TABLES.get_or_init(|| {
        let record = match pyjson::loads(include_str!("html_entities.json")) {
            Ok(record) => record,
            Err(error) => panic!("html_entities.json is exported JSON: {}", error.message),
        };
        let text = |value: &Json| value.as_str().unwrap_or_default().to_owned();
        let html5 = record["html5"].as_object().map_or_else(HashMap::new, |map| {
            map.iter().map(|(name, value)| (name.clone(), text(value))).collect()
        });
        let invalid_charrefs = record["invalid_charrefs"].as_object().map_or_else(HashMap::new, |map| {
            map.iter().filter_map(|(number, value)| Some((number.parse().ok()?, text(value)))).collect()
        });
        let invalid_codepoints = record["invalid_codepoints"].as_array().map_or_else(HashSet::new, |items| {
            items
                .iter()
                .filter_map(|item| item.as_u64().and_then(|number| u32::try_from(number).ok()))
                .collect()
        });
        Entities { html5, invalid_charrefs, invalid_codepoints }
    })
}

/// `_replace_charref`'s numeric branch for the digits after `#` (or `#x`).
fn numeric_reference(digits: &str, radix: u32) -> String {
    let tables = entities();
    // Python's `int` has no limit; anything past U+10FFFF answers U+FFFD all the same.
    let number = u64::from_str_radix(digits, radix).ok().filter(|number| *number <= 0x10_FFFF);
    let Some(number) = number.and_then(|number| u32::try_from(number).ok()) else {
        return "\u{FFFD}".into();
    };
    if let Some(text) = tables.invalid_charrefs.get(&number) {
        return text.clone();
    }
    if (0xD800..=0xDFFF).contains(&number) {
        return "\u{FFFD}".into();
    }
    if tables.invalid_codepoints.contains(&number) {
        return String::new();
    }
    char::from_u32(number).map_or_else(|| "\u{FFFD}".into(), String::from)
}

/// `html.unescape(s)`: every named and numeric reference, by the HTML5 rules.
pub fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let tables = entities();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        // `&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\f <&#;]{1,32};?)`, its alternatives in order.
        let mut taken = 0;
        if let Some(digits) = after.strip_prefix('#') {
            let decimal = digits.bytes().take_while(u8::is_ascii_digit).count();
            if decimal > 0 {
                let semicolon = usize::from(digits[decimal..].starts_with(';'));
                out.push_str(&numeric_reference(&digits[..decimal], 10));
                taken = 1 + decimal + semicolon;
            } else if let Some(hex) = digits.strip_prefix(['x', 'X']) {
                let length = hex.bytes().take_while(u8::is_ascii_hexdigit).count();
                if length > 0 {
                    let semicolon = usize::from(hex[length..].starts_with(';'));
                    out.push_str(&numeric_reference(&hex[..length], 16));
                    taken = 2 + length + semicolon;
                }
            }
        } else {
            let name: String = after
                .chars()
                .take_while(|c| !matches!(c, '\t' | '\n' | '\u{0c}' | ' ' | '<' | '&' | '#' | ';'))
                .take(32)
                .collect();
            if !name.is_empty() {
                let semicolon = usize::from(after[name.len()..].starts_with(';'));
                let reference = &after[..name.len() + semicolon];
                if let Some(value) = tables.html5.get(reference) {
                    out.push_str(value);
                } else {
                    // The longest matching name, as the standard defines it.
                    let chars: Vec<(usize, char)> = reference.char_indices().collect();
                    let mut found = false;
                    for x in (2..chars.len()).rev() {
                        let cut = chars[x].0;
                        if let Some(value) = tables.html5.get(&reference[..cut]) {
                            out.push_str(value);
                            out.push_str(&reference[cut..]);
                            found = true;
                            break;
                        }
                    }
                    if !found {
                        out.push('&');
                        out.push_str(reference);
                    }
                }
                taken = name.len() + semicolon;
            }
        }
        if taken == 0 {
            out.push('&');
        }
        rest = &after[taken..];
    }
    out.push_str(rest);
    out
}

/// Python's `\s` as a character-class body: every `str.isspace()` character.
fn space_class() -> &'static str {
    static CLASS: OnceLock<String> = OnceLock::new();
    CLASS.get_or_init(|| {
        (0..=0x3000u32)
            .filter_map(char::from_u32)
            .filter(|c| is_space(*c))
            .map(|c| format!("\\x{{{:x}}}", u32::from(c)))
            .collect()
    })
}

struct Patterns {
    tagfind: Regex,
    attrfind: Regex,
    locatestarttagend: Regex,
    endtagfind: Regex,
    commentclose: Regex,
    markedsectionclose: Regex,
    msmarkedsectionclose: Regex,
    declname: Regex,
    /// The HTML5 tokenizer's `tagfind_tolerant`, `attrfind_tolerant`, `locatetagend`,
    /// `commentclose` and `commentabruptclose`.
    tagfind_html5: Regex,
    attrfind_html5: Regex,
    locatetagend: Regex,
    commentclose_html5: Regex,
    commentabruptclose: Regex,
}

fn compile(pattern: &str) -> Regex {
    let pattern = pattern.replace("\\s", &format!("[{}]", space_class()));
    match Regex::new(&pattern) {
        Ok(regex) => regex,
        Err(error) => panic!("html.parser pattern compiles: {error}"),
    }
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        tagfind: compile(r"([a-zA-Z][^\t\n\r\x0c />\x00]*)(?:\s|/(?!>))*"),
        attrfind: compile(
            r#"((?<=['"\s/])[^\s/>][^\s/=>]*)(\s*=+\s*('[^']*'|"[^"]*"|(?!['"])[^>\s]*))?(?:\s|/(?!>))*"#,
        ),
        locatestarttagend: compile(concat!(
            r"<[a-zA-Z][^\t\n\r\x0c />\x00]*",
            r"(?:[\s/]*",
            r#"(?:(?<=['"\s/])[^\s/>][^\s/=>]*"#,
            r#"(?:\s*=+\s*(?:'[^']*'|"[^"]*"|(?!['"])[^>\s]*)\s*)?(?:\s|/(?!>))*"#,
            r")*",
            r")?",
            r"\s*",
        )),
        endtagfind: compile(r"</\s*([a-zA-Z][-.a-zA-Z0-9:_]*)\s*>"),
        commentclose: compile(r"--\s*>"),
        markedsectionclose: compile(r"]\s*]\s*>"),
        msmarkedsectionclose: compile(r"]\s*>"),
        declname: compile(r"[a-zA-Z][-_.a-zA-Z0-9]*\s*"),
        tagfind_html5: compile(r"([a-zA-Z][^\t\n\r\x0c />]*)(?:[\t\n\r\x0c ]|/(?!>))*"),
        attrfind_html5: compile(concat!(
            r#"((?<=['"\t\n\r\x0c /])[^\t\n\r\x0c />][^\t\n\r\x0c /=>]*)"#,
            r#"([\t\n\r\x0c ]*=[\t\n\r\x0c ]*('[^']*'|"[^"]*"|(?!['"])[^>\t\n\r\x0c ]*))?"#,
            r"(?:[\t\n\r\x0c ]|/(?!>))*",
        )),
        locatetagend: compile(concat!(
            r"[a-zA-Z][^\t\n\r\x0c />]*",
            r"[\t\n\r\x0c /]*",
            r#"(?:(?<=['"\t\n\r\x0c /])[^\t\n\r\x0c />][^\t\n\r\x0c /=>]*"#,
            r#"(?:[\t\n\r\x0c ]*=[\t\n\r\x0c ]*(?:'[^']*'|"[^"]*"|(?!['"])[^>\t\n\r\x0c ]*))?"#,
            r"[\t\n\r\x0c /]*",
            r")*",
            r">?",
        )),
        commentclose_html5: compile(r"--!?>"),
        commentabruptclose: compile(r"-?>"),
    })
}

/// `pattern.match(text, at)`: the match that starts exactly at `at` (a search from `at` finds
/// it first when there is one; lookbehind still sees the text before `at`).
fn match_at<'t>(pattern: &Regex, text: &'t str, at: usize) -> Option<fancy_regex::Captures<'t>> {
    let captures = pattern.captures_from_pos(text, at).ok().flatten()?;
    (captures.get(0)?.start() == at).then_some(captures)
}

/// `pattern.search(text, at)`: the first match at or after `at`.
fn search_from(pattern: &Regex, text: &str, at: usize) -> Option<(usize, usize)> {
    let found = pattern.find_from_pos(text, at).ok().flatten()?;
    Some((found.start(), found.end()))
}

/// `" ".join(text.split())`.
fn normalized(text: &str) -> String {
    text.split(is_space).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Python's `str.lower()`.
fn lower(text: &str) -> String {
    text.to_lowercase()
}

/// The `</\s*script\s*>` or `</\s*style\s*>` search of `set_cdata_mode`, with `re.IGNORECASE`:
/// a letter also matches its other case and the characters `sre` folds into it (`ſ` for `s`,
/// `ı` and `İ` for `i`).
fn cdata_end(text: &str, at: usize, element: &str) -> Option<usize> {
    let letter = |c: char, want: char| -> bool {
        c.to_lowercase().eq(std::iter::once(want))
            || c == want.to_ascii_uppercase()
            || (want == 's' && c == '\u{017F}')
            || (want == 'i' && matches!(c, '\u{0131}' | '\u{0130}'))
            || (want == 'k' && c == '\u{212A}')
    };
    let mut start = at;
    while let Some(offset) = text[start..].find("</") {
        let begin = start + offset;
        let mut chars = text[begin + 2..].char_indices().peekable();
        let mut position = begin + 2;
        while let Some(&(index, c)) = chars.peek() {
            if !is_space(c) {
                break;
            }
            position = begin + 2 + index + c.len_utf8();
            chars.next();
        }
        let mut matched = true;
        for want in element.chars() {
            match chars.next() {
                Some((index, c)) if letter(c, want) => position = begin + 2 + index + c.len_utf8(),
                _ => {
                    matched = false;
                    break;
                }
            }
        }
        if matched {
            while let Some(&(index, c)) = chars.peek() {
                if !is_space(c) {
                    break;
                }
                position = begin + 2 + index + c.len_utf8();
                chars.next();
            }
            if chars.peek().is_some_and(|&(_, c)| c == '>') {
                let _ = position;
                return Some(begin);
            }
        }
        start = begin + 1;
    }
    None
}

/// Which `html.parser` tokenizer a page is read with: what each platform's 0.4.1 owner bundled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tokenizer {
    /// CPython 3.12.11's (the Windows owner): `locatestarttagend_tolerant`, `\s` whitespace,
    /// `script` and `style` as the only raw-text elements, `_markupbase` for `<![`.
    Cpython31211,
    /// The HTML5 tokenizer CPython took into 3.12.12 (the Linux owner's standalone 3.12.13, and
    /// Ubuntu 3.12.3's backport, code for code): `locatetagend`, `[\t\n\r\f ]` whitespace, raw-text
    /// and escapable raw-text elements, and HTML5 comments, CDATA and bogus comments.
    Html5,
}

impl Tokenizer {
    /// The tokenizer the current platform's 0.4.1 owner shipped.
    pub fn shipped() -> Self {
        if cfg!(target_os = "linux") {
            Self::Html5
        } else {
            Self::Cpython31211
        }
    }
}

/// The HTML5 tokenizer's `[\t\n\r\f ]`.
fn html5_space(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{0c}' | ' ')
}

/// The HTML5 tokenizer's `set_cdata_mode` search: `</elem(?=[\t\n\r\f />])` with
/// `re.IGNORECASE | re.ASCII` (only ASCII letters fold); `plaintext`'s `\Z` is the end.
fn html5_cdata_end(text: &str, at: usize, element: &str) -> Option<usize> {
    if element == "plaintext" {
        return Some(text.len());
    }
    let bytes = text.as_bytes();
    let mut start = at;
    while let Some(offset) = text[start..].find("</") {
        let begin = start + offset;
        let name_end = begin + 2 + element.len();
        let named =
            bytes.get(begin + 2..name_end).is_some_and(|name| name.eq_ignore_ascii_case(element.as_bytes()));
        if named && bytes.get(name_end).is_some_and(|next| b"\t\n\r\x0c />".contains(next)) {
            return Some(begin);
        }
        start = begin + 1;
    }
    None
}

/// `_SearchResultParser`: the bounded result fields of one page.
struct ResultParser {
    tokenizer: Tokenizer,
    results: Vec<JsonMap>,
    /// `title`, `url`, `description`.
    current: Option<[String; 3]>,
    field: Option<usize>,
    parts: Vec<String>,
    cdata_elem: Option<String>,
    /// The HTML5 tokenizer's `_escapable`: data is unescaped outside raw text.
    escapable: bool,
}

impl ResultParser {
    fn new(tokenizer: Tokenizer) -> Self {
        Self {
            tokenizer,
            results: Vec::new(),
            current: None,
            field: None,
            parts: Vec::new(),
            cdata_elem: None,
            escapable: true,
        }
    }

    fn handle_starttag(&mut self, tag: &str, attrs: &[(String, Option<String>)]) -> Result<(), String> {
        if tag != "a" {
            return Ok(());
        }
        let mut values: Vec<(String, String)> = Vec::new();
        for (key, value) in attrs {
            let value = value.clone().unwrap_or_default();
            match values.iter_mut().find(|(existing, _)| existing == key) {
                Some(entry) => entry.1 = value,
                None => values.push((key.clone(), value)),
            }
        }
        let get =
            |name: &str| values.iter().find(|(key, _)| key == name).map_or("", |(_, value)| value.as_str());
        let classes: Vec<&str> = get("class").split(is_space).filter(|word| !word.is_empty()).collect();
        if classes.contains(&"result__a") {
            self.current = Some([String::new(), search_result_url(get("href"))?, String::new()]);
            self.field = Some(0);
            self.parts.clear();
        } else if classes.contains(&"result__snippet") && self.current.is_some() {
            self.field = Some(2);
            self.parts.clear();
        }
        Ok(())
    }

    fn handle_data(&mut self, data: &str) {
        if self.field.is_some() {
            self.parts.push(data.to_owned());
        }
    }

    fn handle_endtag(&mut self, tag: &str) {
        let (Some(field), true) = (self.field, tag == "a") else { return };
        let Some(current) = self.current.as_mut() else { return };
        current[field] = normalized(&self.parts.concat());
        if field == 2 {
            if !current[0].is_empty() && !current[1].is_empty() {
                let mut result = JsonMap::new();
                result.insert("title".into(), Json::from(current[0].clone()));
                result.insert("url".into(), Json::from(current[1].clone()));
                result.insert("description".into(), Json::from(current[2].clone()));
                self.results.push(result);
            }
            self.current = None;
        }
        self.field = None;
        self.parts.clear();
    }

    /// `goahead(0)` after `feed(data)`: as far as the data allows, the rest left unread.
    fn goahead(&mut self, raw: &str) -> Result<(), String> {
        if self.tokenizer == Tokenizer::Html5 {
            return self.goahead_html5(raw);
        }
        let n = raw.len();
        let mut i = 0;
        while i < n {
            let j = match &self.cdata_elem {
                None => match raw[i..].find('<') {
                    Some(offset) => i + offset,
                    None => {
                        // A reference cut at the end of the buffer waits for more text.
                        let total = raw.chars().count();
                        let from = total.saturating_sub(34);
                        let from = raw.char_indices().nth(from).map_or(n, |(index, _)| index).max(i);
                        if let Some(offset) = raw[from..].rfind('&') {
                            let amp = from + offset;
                            if !raw[amp..].chars().any(|c| is_space(c) || c == ';') {
                                break;
                            }
                        }
                        n
                    }
                },
                Some(element) => match cdata_end(raw, i, element) {
                    Some(at) => at,
                    None => break,
                },
            };
            if i < j {
                if self.cdata_elem.is_none() {
                    self.handle_data(&unescape(&raw[i..j]));
                } else {
                    self.handle_data(&raw[i..j]);
                }
            }
            i = j;
            if i == n {
                break;
            }
            let at = &raw[i..];
            let k = if at.len() > 1 && at.as_bytes()[1].is_ascii_alphabetic() {
                self.parse_starttag(raw, i)?
            } else if at.starts_with("</") {
                self.parse_endtag(raw, i)
            } else if at.starts_with("<!--") {
                parse_comment(raw, i)
            } else if at.starts_with("<?") {
                raw[i + 2..].find('>').map_or(-1, |offset| (i + 2 + offset + 1) as isize)
            } else if at.starts_with("<!") {
                parse_html_declaration(raw, i)?
            } else if i + 1 < n {
                self.handle_data("<");
                (i + 1) as isize
            } else {
                break;
            };
            if k < 0 {
                break;
            }
            i = k as usize;
        }
        Ok(())
    }

    /// `parse_starttag(i)`.
    fn parse_starttag(&mut self, raw: &str, i: usize) -> Result<isize, String> {
        let endpos = check_for_whole_start_tag(raw, i);
        if endpos < 0 {
            return Ok(endpos);
        }
        let endpos = endpos as usize;
        let patterns = patterns();
        let Some(found) = match_at(&patterns.tagfind, raw, i + 1) else {
            return Err("unexpected call to parse_starttag()".into());
        };
        let mut k = found.get(0).map_or(i + 1, |whole| whole.end());
        let tag = lower(found.get(1).map_or("", |name| name.as_str()));
        let mut attrs: Vec<(String, Option<String>)> = Vec::new();
        while k < endpos {
            let Some(attribute) = match_at(&patterns.attrfind, raw, k) else { break };
            let name = attribute.get(1).map_or("", |name| name.as_str());
            let rest = attribute.get(2).map_or("", |rest| rest.as_str());
            let mut value =
                if rest.is_empty() { None } else { attribute.get(3).map(|value| value.as_str().to_owned()) };
            if let Some(text) = &value {
                let quoted = text.len() >= 2
                    && ((text.starts_with('\'') && text.ends_with('\''))
                        || (text.starts_with('"') && text.ends_with('"')));
                // `attrvalue[:1] == "'" == attrvalue[-1:]` holds for a lone quote too.
                let lone = text == "'" || text == "\"";
                if quoted {
                    value = Some(text[1..text.len() - 1].to_owned());
                } else if lone {
                    value = Some(String::new());
                }
            }
            if let Some(text) = &value {
                if !text.is_empty() {
                    value = Some(unescape(text));
                }
            }
            attrs.push((lower(name), value));
            k = attribute.get(0).map_or(k, |whole| whole.end());
        }
        let end = strip(&raw[k.min(endpos)..endpos]);
        if end != ">" && end != "/>" {
            self.handle_data(&raw[i..endpos]);
            return Ok(endpos as isize);
        }
        if end.ends_with("/>") {
            self.handle_starttag(&tag, &attrs)?;
            self.handle_endtag(&tag);
        } else {
            self.handle_starttag(&tag, &attrs)?;
            if tag == "script" || tag == "style" {
                self.cdata_elem = Some(tag);
            }
        }
        Ok(endpos as isize)
    }

    /// `parse_endtag(i)`.
    fn parse_endtag(&mut self, raw: &str, i: usize) -> isize {
        let Some(offset) = raw[i + 1..].find('>') else { return -1 };
        let gtpos = i + 1 + offset + 1;
        let patterns = patterns();
        let Some(found) = match_at(&patterns.endtagfind, raw, i) else {
            if self.cdata_elem.is_some() {
                self.handle_data(&raw[i..gtpos]);
                return gtpos as isize;
            }
            let Some(name) = match_at(&patterns.tagfind, raw, i + 2) else {
                if raw[i..].starts_with("</>") {
                    return (i + 3) as isize;
                }
                return raw[i + 2..].find('>').map_or(-1, |offset| (i + 2 + offset + 1) as isize);
            };
            let tagname = lower(name.get(1).map_or("", |name| name.as_str()));
            let after = name.get(0).map_or(i + 2, |whole| whole.end());
            let gtpos = raw[after..].find('>').map_or(-1, |offset| (after + offset) as isize);
            self.handle_endtag(&tagname);
            return gtpos + 1;
        };
        let elem = lower(found.get(1).map_or("", |name| name.as_str()));
        if let Some(cdata) = &self.cdata_elem {
            if &elem != cdata {
                self.handle_data(&raw[i..gtpos]);
                return gtpos as isize;
            }
        }
        self.handle_endtag(&elem);
        self.cdata_elem = None;
        gtpos as isize
    }
}

impl ResultParser {
    /// The HTML5 tokenizer's `goahead(0)`. Only `_search_result_url` raises here: `<![` and
    /// comments are the tokenizer's own, never `_markupbase`'s.
    fn goahead_html5(&mut self, raw: &str) -> Result<(), String> {
        let n = raw.len();
        let mut i = 0;
        while i < n {
            let j = match &self.cdata_elem {
                None => match raw[i..].find('<') {
                    Some(offset) => i + offset,
                    None => {
                        // `rawdata.rfind('&', max(i, n-34))`, then `[\t\n\r\f ;]` after it.
                        let total = raw.chars().count();
                        let from = total.saturating_sub(34);
                        let from = raw.char_indices().nth(from).map_or(n, |(index, _)| index).max(i);
                        if let Some(offset) = raw[from..].rfind('&') {
                            let amp = from + offset;
                            if !raw[amp..].chars().any(|c| html5_space(c) || c == ';') {
                                break;
                            }
                        }
                        n
                    }
                },
                Some(element) => match html5_cdata_end(raw, i, element) {
                    Some(at) => at,
                    None => break,
                },
            };
            if i < j {
                if self.escapable {
                    self.handle_data(&unescape(&raw[i..j]));
                } else {
                    self.handle_data(&raw[i..j]);
                }
            }
            i = j;
            if i == n {
                break;
            }
            let at = &raw[i..];
            let k = if at.len() > 1 && at.as_bytes()[1].is_ascii_alphabetic() {
                self.parse_starttag_html5(raw, i)?
            } else if at.starts_with("</") {
                self.parse_endtag_html5(raw, i)
            } else if at.starts_with("<!--") {
                parse_comment_html5(raw, i)
            } else if at.starts_with("<?") {
                raw[i + 2..].find('>').map_or(-1, |offset| (i + 2 + offset + 1) as isize)
            } else if at.starts_with("<!") {
                parse_html_declaration_html5(raw, i)
            } else if i + 1 < n {
                self.handle_data("<");
                (i + 1) as isize
            } else {
                break;
            };
            if k < 0 {
                break;
            }
            i = k as usize;
        }
        Ok(())
    }

    /// The HTML5 tokenizer's `parse_starttag(i)`, with its `check_for_whole_start_tag`.
    fn parse_starttag_html5(&mut self, raw: &str, i: usize) -> Result<isize, String> {
        let patterns = patterns();
        // `locatetagend` ends with `>?`, so it matches after `<` and a letter.
        let Some(located) = match_at(&patterns.locatetagend, raw, i + 1) else { return Ok(-1) };
        let endpos = located.get(0).map_or(i + 1, |whole| whole.end());
        if !raw[..endpos].ends_with('>') {
            return Ok(-1);
        }
        let Some(found) = match_at(&patterns.tagfind_html5, raw, i + 1) else {
            return Err("unexpected call to parse_starttag()".into());
        };
        let mut k = found.get(0).map_or(i + 1, |whole| whole.end());
        let tag = lower(found.get(1).map_or("", |name| name.as_str()));
        let mut attrs: Vec<(String, Option<String>)> = Vec::new();
        while k < endpos {
            let Some(attribute) = match_at(&patterns.attrfind_html5, raw, k) else { break };
            let name = attribute.get(1).map_or("", |name| name.as_str());
            let rest = attribute.get(2).map_or("", |rest| rest.as_str());
            let mut value =
                if rest.is_empty() { None } else { attribute.get(3).map(|value| value.as_str().to_owned()) };
            if let Some(text) = &value {
                let quoted = text.len() >= 2
                    && ((text.starts_with('\'') && text.ends_with('\''))
                        || (text.starts_with('"') && text.ends_with('"')));
                // `attrvalue[:1] == "'" == attrvalue[-1:]` holds for a lone quote too.
                let lone = text == "'" || text == "\"";
                if quoted {
                    value = Some(text[1..text.len() - 1].to_owned());
                } else if lone {
                    value = Some(String::new());
                }
            }
            if let Some(text) = &value {
                if !text.is_empty() {
                    value = Some(unescape(text));
                }
            }
            attrs.push((lower(name), value));
            k = attribute.get(0).map_or(k, |whole| whole.end());
        }
        let end = strip(&raw[k.min(endpos)..endpos]);
        if end != ">" && end != "/>" {
            self.handle_data(&raw[i..endpos]);
            return Ok(endpos as isize);
        }
        if end.ends_with("/>") {
            self.handle_starttag(&tag, &attrs)?;
            self.handle_endtag(&tag);
        } else {
            self.handle_starttag(&tag, &attrs)?;
            // `CDATA_CONTENT_ELEMENTS` (raw text; `scripting` is false, so not `noscript`),
            // `plaintext`, then `RCDATA_CONTENT_ELEMENTS` (escapable raw text).
            const RAW_TEXT: [&str; 7] =
                ["script", "style", "xmp", "iframe", "noembed", "noframes", "plaintext"];
            if RAW_TEXT.contains(&tag.as_str()) {
                self.cdata_elem = Some(tag);
                self.escapable = false;
            } else if tag == "textarea" || tag == "title" {
                self.cdata_elem = Some(tag);
                self.escapable = true;
            }
        }
        Ok(endpos as isize)
    }

    /// The HTML5 tokenizer's `parse_endtag(i)`.
    fn parse_endtag_html5(&mut self, raw: &str, i: usize) -> isize {
        if !raw[i + 2..].contains('>') {
            return -1;
        }
        if !raw.as_bytes().get(i + 2).is_some_and(u8::is_ascii_alphabetic) {
            if raw[i + 2..].starts_with('>') {
                // `</>` is ignored.
                return (i + 3) as isize;
            }
            // `parse_bogus_comment(i)`.
            return raw[i + 2..].find('>').map_or(-1, |offset| (i + 2 + offset + 1) as isize);
        }
        let patterns = patterns();
        let Some(located) = match_at(&patterns.locatetagend, raw, i + 2) else { return -1 };
        let j = located.get(0).map_or(i + 2, |whole| whole.end());
        if !raw[..j].ends_with('>') {
            return -1;
        }
        let Some(found) = match_at(&patterns.tagfind_html5, raw, i + 2) else { return -1 };
        let tag = lower(found.get(1).map_or("", |name| name.as_str()));
        self.handle_endtag(&tag);
        // `clear_cdata_mode()`.
        self.cdata_elem = None;
        self.escapable = true;
        j as isize
    }
}

/// The HTML5 tokenizer's `parse_comment(i)`: `--!?>`, else an abrupt `-?>` straight after `<!--`.
fn parse_comment_html5(raw: &str, i: usize) -> isize {
    let patterns = patterns();
    if let Some((_, end)) = search_from(&patterns.commentclose_html5, raw, i + 4) {
        return end as isize;
    }
    match_at(&patterns.commentabruptclose, raw, i + 4)
        .and_then(|found| found.get(0).map(|whole| whole.end() as isize))
        .unwrap_or(-1)
}

/// The HTML5 tokenizer's `parse_html_declaration(i)` (`_support_cdata` is never turned off).
fn parse_html_declaration_html5(raw: &str, i: usize) -> isize {
    let at = &raw[i..];
    let find = |needle: &str, from: usize| raw[from..].find(needle).map(|offset| from + offset);
    if at.starts_with("<!--") {
        return parse_comment_html5(raw, i);
    }
    if at.starts_with("<![CDATA[") {
        return find("]]>", i + 9).map_or(-1, |j| (j + 3) as isize);
    }
    let head: String = at.chars().take(9).collect();
    if lower(&head) == "<!doctype" {
        return find(">", i + head.len()).map_or(-1, |gtpos| (gtpos + 1) as isize);
    }
    if at.starts_with("<![") {
        return find(">", i + 3).map_or(-1, |j| (j + 1) as isize);
    }
    // `parse_bogus_comment(i)`.
    find(">", i + 2).map_or(-1, |pos| (pos + 1) as isize)
}

/// `check_for_whole_start_tag(i)`: the start tag's end, or -1 when it may continue.
fn check_for_whole_start_tag(raw: &str, i: usize) -> isize {
    let Some(found) = match_at(&patterns().locatestarttagend, raw, i) else {
        // `locatestarttagend_tolerant` always matches after `starttagopen`.
        return -1;
    };
    let j = found.get(0).map_or(i, |whole| whole.end());
    let next = raw[j..].chars().next();
    match next {
        Some('>') => (j + 1) as isize,
        Some('/') => {
            if raw[j..].starts_with("/>") {
                (j + 2) as isize
            } else {
                -1
            }
        }
        None => -1,
        Some(c) if c.is_ascii_alphabetic() || c == '=' || c == '/' => -1,
        Some(_) => {
            if j > i {
                j as isize
            } else {
                (i + 1) as isize
            }
        }
    }
}

/// `_markupbase.parse_comment(i)`.
fn parse_comment(raw: &str, i: usize) -> isize {
    search_from(&patterns().commentclose, raw, i + 4).map_or(-1, |(_, end)| end as isize)
}

/// `parse_html_declaration(i)`.
fn parse_html_declaration(raw: &str, i: usize) -> Result<isize, String> {
    let at = &raw[i..];
    if at.starts_with("<!--") {
        return Ok(parse_comment(raw, i));
    }
    if at.starts_with("<![") {
        return parse_marked_section(raw, i);
    }
    let head: String = at.chars().take(9).collect();
    if lower(&head) == "<!doctype" {
        let from = i + head.len();
        return Ok(raw[from..].find('>').map_or(-1, |offset| (from + offset + 1) as isize));
    }
    // `parse_bogus_comment(i)`.
    Ok(raw[i + 2..].find('>').map_or(-1, |offset| (i + 2 + offset + 1) as isize))
}

/// `_markupbase.parse_marked_section(i)`, with `_scan_name`.
fn parse_marked_section(raw: &str, i: usize) -> Result<isize, String> {
    let start = i + 3;
    if start == raw.len() {
        return Ok(-1);
    }
    let patterns = patterns();
    let Some(found) = match_at(&patterns.declname, raw, start) else {
        let context: String = raw[i..].chars().take(20).collect();
        return Err(format!("expected name token at {}", repr(&context)));
    };
    let whole = found.get(0).map_or("", |whole| whole.as_str());
    if start + whole.len() == raw.len() {
        return Ok(-1);
    }
    let name = lower(strip(whole));
    let end = start + whole.len();
    let close = match name.as_str() {
        "temp" | "cdata" | "ignore" | "include" | "rcdata" => &patterns.markedsectionclose,
        "if" | "else" | "endif" => &patterns.msmarkedsectionclose,
        _ => {
            return Err(format!("unknown status keyword {} in marked section", repr(&raw[start..end])));
        }
    };
    Ok(search_from(close, raw, start).map_or(-1, |(_, end)| end as isize))
}

/// `_WHATWG_C0_CONTROL_OR_SPACE`.
fn c0_or_space(c: char) -> bool {
    c <= ' '
}

/// `ipaddress.ip_address(hostname)`: whether it is an IPv4 address, or Python's refusal.
fn ip_address(hostname: &str) -> Result<bool, String> {
    let refusal = || format!("{} does not appear to be an IPv4 or IPv6 address", repr(hostname));
    if hostname.parse::<std::net::Ipv4Addr>().is_ok() {
        return Ok(true);
    }
    // IPv6 with an optional scope (`%zone`, nonempty and without another `%`).
    let (address, scope) = match hostname.split_once('%') {
        Some((address, scope)) => (address, Some(scope)),
        None => (hostname, None),
    };
    if scope.is_some_and(|scope| scope.is_empty() || scope.contains('%')) {
        return Err(refusal());
    }
    if address.is_ascii() && address.parse::<std::net::Ipv6Addr>().is_ok() {
        return Ok(false);
    }
    Err(refusal())
}

/// `urlsplit`'s `_check_bracketed_netloc(netloc)`.
fn check_bracketed_netloc(netloc: &str) -> Result<(), String> {
    let invalid = || "Invalid IPv6 URL".to_owned();
    let host_and_port = netloc.rsplit_once('@').map_or(netloc, |(_, rest)| rest);
    let hostname = match host_and_port.split_once('[') {
        Some((before, bracketed)) => {
            if !before.is_empty() {
                return Err(invalid());
            }
            let (hostname, port) = bracketed.split_once(']').unwrap_or((bracketed, ""));
            if !port.is_empty() && !port.starts_with(':') {
                return Err(invalid());
            }
            hostname
        }
        None => host_and_port.split_once(':').map_or(host_and_port, |(hostname, _)| hostname),
    };
    // `_check_bracketed_host(hostname)`.
    if let Some(future) = hostname.strip_prefix('v') {
        let future = future.split_once('.').is_some_and(|(digits, rest)| {
            !digits.is_empty()
                && digits.bytes().all(|byte| byte.is_ascii_hexdigit())
                && !rest.is_empty()
                && !rest.contains('\n')
        });
        if !future {
            return Err("IPvFuture address is invalid".into());
        }
        return Ok(());
    }
    if ip_address(hostname)? {
        return Err("An IPv4 address cannot be in brackets".into());
    }
    Ok(())
}

/// `urlsplit`'s `_checknetloc(netloc)`: no character that NFKC turns into a delimiter.
fn check_netloc(netloc: &str) -> Result<(), String> {
    use unicode_normalization::UnicodeNormalization;
    if netloc.is_empty() || netloc.is_ascii() {
        return Ok(());
    }
    let plain: String = netloc.chars().filter(|c| !matches!(c, '@' | ':' | '#' | '?')).collect();
    let normal: String = plain.nfkc().collect();
    if plain == normal {
        return Ok(());
    }
    if normal.chars().any(|c| matches!(c, '/' | '?' | '#' | '@' | ':')) {
        return Err(format!("netloc '{netloc}' contains invalid characters under NFKC normalization"));
    }
    Ok(())
}

/// `urlparse(url).query`, with `urlsplit`'s refusals.
fn url_query(url: &str) -> Result<String, String> {
    let mut url: String =
        url.trim_start_matches(c0_or_space).chars().filter(|c| !matches!(c, '\t' | '\r' | '\n')).collect();
    if let Some(colon) = url.find(':') {
        let scheme = &url[..colon];
        let valid = colon > 0
            && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if valid {
            url = url[colon + 1..].to_owned();
        }
    }
    let mut netloc = String::new();
    if url.starts_with("//") {
        let end = url[2..].find(['/', '?', '#']).map_or(url.len(), |offset| offset + 2);
        netloc = url[2..end].to_owned();
        url = url[end..].to_owned();
        if netloc.contains('[') != netloc.contains(']') {
            return Err("Invalid IPv6 URL".into());
        }
        if netloc.contains('[') && netloc.contains(']') {
            check_bracketed_netloc(&netloc)?;
        }
    }
    if let Some((before, _)) = url.split_once('#') {
        url = before.to_owned();
    }
    let query = url.split_once('?').map_or(String::new(), |(_, query)| query.to_owned());
    check_netloc(&netloc)?;
    Ok(query)
}

/// `unquote(text)`: percent escapes decoded as UTF-8, invalid sequences replaced.
fn unquote(text: &str) -> String {
    if !text.contains('%') {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
            && bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit)
        {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("00");
            pending.push(u8::from_str_radix(hex, 16).unwrap_or(0));
            index += 3;
            continue;
        }
        if !pending.is_empty() {
            out.push_str(&String::from_utf8_lossy(&pending));
            pending.clear();
        }
        let c = text[index..].chars().next().unwrap_or('\u{FFFD}');
        out.push(c);
        index += c.len_utf8();
    }
    if !pending.is_empty() {
        out.push_str(&String::from_utf8_lossy(&pending));
    }
    out
}

/// `parse_qs(query).get(name)`'s first value (`keep_blank_values=False`, `&` separators).
fn first_query_value(query: &str, wanted: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let Some((name, value)) = pair.split_once('=') else { continue };
        if value.is_empty() {
            continue;
        }
        if unquote(&name.replace('+', " ")) == wanted {
            return Some(unquote(&value.replace('+', " ")));
        }
    }
    None
}

/// `_search_result_url(raw_url)`: the result's own address, out of a redirect link.
pub fn search_result_url(raw_url: &str) -> Result<String, String> {
    let decoded = unescape(raw_url);
    let query = url_query(&decoded)?;
    Ok(first_query_value(&query, "uddg").unwrap_or(decoded))
}

/// `_SearchResultParser().feed(text)` and its `results`, or the text of the exception it raises.
pub fn search_results(page: &str) -> Result<Vec<JsonMap>, String> {
    search_results_with(page, Tokenizer::shipped())
}

/// [`search_results`] in a given tokenizer: the tests read each platform's vectors with its own.
pub fn search_results_with(page: &str, tokenizer: Tokenizer) -> Result<Vec<JsonMap>, String> {
    let mut parser = ResultParser::new(tokenizer);
    parser.goahead(page)?;
    Ok(parser.results)
}

/// `https://html.duckduckgo.com/html/`, where `tool_web_search` asks.
pub const SEARCH_ENDPOINT: &str = "https://html.duckduckgo.com/html/";

/// The `User-Agent` the search sends.
const USER_AGENT: &str = "Sylvia GM-Builder/0.1 (+local desktop agent)";

fn failure(error: String) -> Json {
    let mut answer = JsonMap::new();
    answer.insert("success".into(), Json::Bool(false));
    answer.insert("error".into(), Json::from(error));
    Json::Object(answer)
}

/// `tool_web_search(params, context)`: current public sources through DuckDuckGo's HTML
/// endpoint (`SEARCH_ENDPOINT`; a test names its own). An error is the exception the tool
/// raises.
pub fn tool_web_search_at(params: &JsonMap, endpoint: &str, tokenizer: Tokenizer) -> Result<Json, String> {
    let query = params.get("query");
    let limit = params.get("limit").cloned().unwrap_or(Json::from(5));
    let Some(Json::String(query)) =
        query.filter(|query| query.as_str().is_some_and(|text| !strip(text).is_empty()))
    else {
        return Ok(failure("Web search query must be nonempty text".into()));
    };
    let Some(limit) = limit.as_i64().filter(|limit| (1..=10).contains(limit)) else {
        return Ok(failure("Web search limit must be an integer from 1 to 10".into()));
    };
    let query = strip(query).to_owned();
    // `httpx.get(..., timeout=15.0, follow_redirects=True)`: a client of its own, from the
    // environment's proxies and certificates.
    let settings = sylvia_provider::net::ClientSettings {
        follow_redirects: true,
        ..sylvia_provider::net::ClientSettings::plain(15.0)
    };
    let headers = vec![("User-Agent".to_owned(), USER_AGENT.to_owned())];
    let (endpoint, asked) = (endpoint.to_owned(), query.clone());
    let fetched = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        match runtime {
            Ok(runtime) => runtime.block_on(sylvia_provider::net::httpx_get(
                &settings,
                &endpoint,
                &[("q", asked.as_str())],
                &headers,
            )),
            Err(error) => Err(sylvia_provider::net::HttpxFailure::Client(error.to_string())),
        }
    })
    .join()
    .map_err(|_| "Web search request panicked".to_owned())?;
    let response = match fetched {
        Ok(response) => response,
        Err(sylvia_provider::net::HttpxFailure::Http(error)) => {
            return Ok(failure(format!("Web search failed: {}", error.class)));
        }
        Err(sylvia_provider::net::HttpxFailure::Client(message)) => return Err(message),
    };
    if let Err(error) = response.raise_for_status() {
        return Ok(failure(format!("Web search failed: {}", error.class)));
    }
    let results = search_results_with(&response.text(), tokenizer)?;
    let limited: Vec<Json> =
        results.into_iter().take(usize::try_from(limit).unwrap_or(0)).map(Json::Object).collect();
    let mut answer = JsonMap::new();
    answer.insert("success".into(), Json::Bool(true));
    answer.insert("query".into(), Json::from(query));
    answer.insert("results".into(), Json::Array(limited));
    Ok(Json::Object(answer))
}
