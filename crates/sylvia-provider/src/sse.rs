//! Server-sent events as the OpenAI SDK reads them (`openai/_streaming.py`), plus Sylvia's
//! `DoneTrackingStream` (`provider/_native_output.py`), which watches the raw bytes for the
//! `[DONE]` sentinel the SDK hides.
//!
//! Bytes arrive in whatever pieces the network delivers. The decoder keeps the SDK's exact
//! rules: a piece is split into lines keeping their endings, lines accumulate until the data
//! ends with a blank line (`\r\r`, `\n\n` or `\r\n\r\n`), and each such block is decoded line by
//! line per the SSE specification. Data left without a closing blank line at the end of the
//! stream yields no event.
//!
//! The SDK decodes lazily: each event is handled before the next line is read, so a line that
//! is not UTF-8 fails the stream only after the events before it, and not at all if one of them
//! ends the stream (`[DONE]`, an error). [`SseDecoder::feed`] keeps that order: its events come
//! first and a failure, if any, last.

use crate::json_value::Malformed;
use sylvia_base::Json;

/// One decoded event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerSentEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
    pub retry: Option<i64>,
}

/// `bytes.splitlines(keepends=True)`: splits after `\n`, `\r` or `\r\n`.
fn split_lines_keep(data: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < data.len() {
        match data[index] {
            b'\n' => {
                lines.push(&data[start..=index]);
                start = index + 1;
            }
            b'\r' => {
                let end = if data.get(index + 1) == Some(&b'\n') { index + 1 } else { index };
                lines.push(&data[start..=end]);
                index = end;
                start = end + 1;
            }
            _ => {}
        }
        index += 1;
    }
    if start < data.len() {
        lines.push(&data[start..]);
    }
    lines
}

fn strip_line_ending(line: &[u8]) -> &[u8] {
    if let Some(rest) = line.strip_suffix(b"\r\n") {
        rest
    } else if let Some(rest) = line.strip_suffix(b"\n").or_else(|| line.strip_suffix(b"\r")) {
        rest
    } else {
        line
    }
}

/// One decoded event, or the line that is not UTF-8, which ends the stream.
pub type Decoded = Result<ServerSentEvent, Malformed>;

/// `SSEDecoder` with `_aiter_chunks`.
#[derive(Debug, Default)]
pub struct SseDecoder {
    pending: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
    last_event_id: Option<String>,
    retry: Option<i64>,
}

impl SseDecoder {
    /// A fresh decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one piece of bytes as received; returns the events completed by it, in order, ending
    /// with the failure if a line is not UTF-8.
    pub fn feed(&mut self, piece: &[u8]) -> Vec<Decoded> {
        let mut events = Vec::new();
        for line in split_lines_keep(piece) {
            self.pending.extend_from_slice(line);
            if self.pending.ends_with(b"\r\r")
                || self.pending.ends_with(b"\n\n")
                || self.pending.ends_with(b"\r\n\r\n")
            {
                let block = std::mem::take(&mut self.pending);
                if !self.decode_block(&block, &mut events) {
                    break;
                }
            }
        }
        events
    }

    /// The end of the byte stream: a final block without its blank line is still decoded line by
    /// line, which completes an event only if it contains an empty line.
    pub fn finish(&mut self) -> Vec<Decoded> {
        let mut events = Vec::new();
        if !self.pending.is_empty() {
            let block = std::mem::take(&mut self.pending);
            self.decode_block(&block, &mut events);
        }
        events
    }

    /// Decodes a block's lines until one is not UTF-8; false after that failure.
    fn decode_block(&mut self, block: &[u8], events: &mut Vec<Decoded>) -> bool {
        // chunk.splitlines(): the same separators, endings removed.
        for raw in split_lines_keep(block) {
            match std::str::from_utf8(strip_line_ending(raw)) {
                Ok(line) => events.extend(self.decode(line).map(Ok)),
                Err(error) => {
                    events.push(Err(Malformed(format!("'utf-8' codec can't decode bytes: {error}"))));
                    return false;
                }
            }
        }
        true
    }

    /// `SSEDecoder.decode(line)`.
    fn decode(&mut self, line: &str) -> Option<ServerSentEvent> {
        if line.is_empty() {
            if self.event.as_deref().unwrap_or("").is_empty()
                && self.data.is_empty()
                && self.last_event_id.as_deref().unwrap_or("").is_empty()
                && self.retry.is_none()
            {
                return None;
            }
            let event = ServerSentEvent {
                event: self.event.take().filter(|name| !name.is_empty()),
                data: std::mem::take(&mut self.data).join("\n"),
                id: self.last_event_id.clone(),
                retry: self.retry.take(),
            };
            return Some(event);
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_owned()),
            "data" => self.data.push(value.to_owned()),
            "id" => {
                if !value.contains('\0') {
                    self.last_event_id = Some(value.to_owned());
                }
            }
            "retry" => {
                // The field is ASCII digits (the SSE standard); anything else is ignored.
                let digits = !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
                if let Some(retry) = digits.then(|| value.parse::<i64>().ok()).flatten() {
                    self.retry = Some(retry);
                }
            }
            _ => {}
        }
        None
    }
}

/// What the SDK's `AsyncStream` makes of one event.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamItem {
    /// `[DONE]`: iteration stops here.
    Done,
    /// A parsed chunk for the transport.
    Chunk(Json),
}

/// `AsyncStream.__stream__` for one event: `[DONE]` stops, an `error` member raises `APIError`,
/// anything else is parsed as JSON (a parse failure raises `JSONDecodeError`).
pub fn stream_item(event: &ServerSentEvent) -> Result<StreamItem, Malformed> {
    if event.data.starts_with("[DONE]") {
        return Ok(StreamItem::Done);
    }
    let data = sylvia_base::json::loads(&event.data).map_err(|error| Malformed(error.message))?;
    if let Some(error) = data.as_object().and_then(|map| map.get("error")) {
        if crate::json_value::is_set(Some(error)) {
            let message = error
                .as_object()
                .and_then(|map| map.get("message"))
                .and_then(Json::as_str)
                .filter(|message| !message.is_empty())
                .unwrap_or("An error occurred during streaming");
            return Err(Malformed(message.to_owned()));
        }
    }
    Ok(StreamItem::Chunk(data))
}

/// Whether an event's `error` member says the service is busy ([`reports_busy`]).
pub fn stream_busy(event: &ServerSentEvent) -> bool {
    sylvia_base::json::loads(&event.data)
        .is_ok_and(|data| data.get("error").is_some_and(crate::error::reports_busy))
}

/// `DoneTrackingStream.observe`: whether the raw bytes so far contained the `[DONE]` sentinel.
#[derive(Debug, Default, Clone)]
pub struct DoneTracker {
    tail: Vec<u8>,
    /// Set once `data: [DONE]` or `data:[DONE]` and a blank line were seen.
    pub done: bool,
}

impl DoneTracker {
    /// Watch one received piece.
    pub fn observe(&mut self, piece: &[u8]) {
        let mut combined = std::mem::take(&mut self.tail);
        combined.extend_from_slice(piece);
        let normalized = replace_crlf(&combined);
        if contains(&normalized, b"data: [DONE]\n\n") || contains(&normalized, b"data:[DONE]\n\n") {
            self.done = true;
        }
        let keep = combined.len().saturating_sub(32);
        self.tail = combined[keep..].to_vec();
    }
}

fn replace_crlf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut index = 0;
    while index < data.len() {
        if data[index] == b'\r' && data.get(index + 1) == Some(&b'\n') {
            out.push(b'\n');
            index += 2;
        } else {
            out.push(data[index]);
            index += 1;
        }
    }
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_events_across_pieces() {
        let mut decoder = SseDecoder::new();
        assert!(decoder.feed(b"data: {\"a\"").is_empty());
        let events: Vec<_> =
            decoder.feed(b":1}\n\ndata: [DONE]\n\n").into_iter().map(Result::unwrap).collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data, "{\"a\":1}");
        assert_eq!(stream_item(&events[1]).unwrap(), StreamItem::Done);
    }

    #[test]
    fn events_before_a_bad_line_come_first() {
        let decoded = SseDecoder::new().feed(b"data: [DONE]\n\ndata: \xff\n\n");
        assert_eq!(decoded.len(), 2);
        assert_eq!(stream_item(decoded[0].as_ref().unwrap()).unwrap(), StreamItem::Done);
        assert!(decoded[1].is_err());
    }

    /// The one cut that changes the events, in the SDK too: a piece ending `\r\r` ends a block,
    /// and the `\n` after it then arrives as an empty line of its own, which dispatches again.
    #[test]
    fn a_cut_between_cr_cr_and_lf_dispatches_twice_as_the_sdk_does() {
        let decode = |pieces: &[&[u8]]| {
            let mut decoder = SseDecoder::new();
            let mut events: Vec<_> = pieces.iter().flat_map(|piece| decoder.feed(piece)).collect();
            events.extend(decoder.finish());
            events.into_iter().map(|event| event.unwrap().id).collect::<Vec<_>>()
        };
        let one = Some("1".to_owned());
        assert_eq!(decode(&[b"id: 1\r\r\n"]), vec![one.clone()]);
        assert_eq!(decode(&[b"id: 1\r\r", b"\n"]), vec![one.clone(), one]);
    }

    mod properties {
        use super::super::*;
        use proptest::prelude::*;
        use proptest::sample::Index;

        /// Bytes from the pieces of an event stream, with any line endings and bytes that are not
        /// UTF-8.
        fn stream() -> impl Strategy<Value = Vec<u8>> {
            let token = prop::sample::select(vec![
                &b"data: "[..],
                b"data:",
                b"event: ",
                b"id: ",
                b"retry: ",
                b":",
                b"x",
                b"12",
                b"{\"a\":1}",
                b"[DONE]",
                b"\n",
                b"\r",
                b"\r\n",
                b"\n\n",
                "é".as_bytes(),
                "\u{1f600}".as_bytes(),
                b"\0",
                b"\xff",
            ]);
            prop::collection::vec(token, 0..60).prop_map(|tokens| tokens.concat())
        }

        /// The bytes in pieces, never splitting a `\r\n`: a cut between `\r\r` and `\n` changes the
        /// events (see `a_cut_between_cr_cr_and_lf_dispatches_twice_as_the_sdk_does`).
        fn cut(bytes: &[u8], cuts: &[Index]) -> Vec<Vec<u8>> {
            let mut points: Vec<usize> = cuts
                .iter()
                .map(|cut| cut.index(bytes.len() + 1))
                .filter(|&point| {
                    !(point > 0 && bytes[point - 1] == b'\r' && bytes.get(point) == Some(&b'\n'))
                })
                .collect();
            points.extend([0, bytes.len()]);
            points.sort_unstable();
            points.dedup();
            points.windows(2).map(|pair| bytes[pair[0]..pair[1]].to_vec()).collect()
        }

        /// Everything a decoder yields for these pieces, up to and including a failure.
        fn decode(pieces: &[Vec<u8>]) -> Vec<Decoded> {
            let mut decoder = SseDecoder::new();
            let mut out: Vec<Decoded> = pieces.iter().flat_map(|piece| decoder.feed(piece)).collect();
            out.extend(decoder.finish());
            if let Some(failed) = out.iter().position(Result::is_err) {
                out.truncate(failed + 1);
            }
            out
        }

        proptest! {
            #[test]
            fn events_do_not_depend_on_the_cuts(bytes in stream(), cuts in prop::collection::vec(any::<Index>(), 0..24)) {
                prop_assert_eq!(decode(&cut(&bytes, &cuts)), decode(std::slice::from_ref(&bytes)));
            }

            #[test]
            fn done_does_not_depend_on_the_cuts(bytes in stream(), cuts in prop::collection::vec(any::<Index>(), 0..24)) {
                let mut whole = DoneTracker::default();
                whole.observe(&bytes);
                let mut pieces = DoneTracker::default();
                for piece in cut(&bytes, &cuts) {
                    pieces.observe(&piece);
                }
                prop_assert_eq!(pieces.done, whole.done);
            }
        }
    }
}
