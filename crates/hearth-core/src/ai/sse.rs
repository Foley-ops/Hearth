//! Server-sent events, as both adapters stream them. Bytes go in as they arrive; whole events come
//! out. Lines are split on `\n` (with `\r\n` accepted), so a UTF-8 character is never cut in half.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::ai) struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub(in crate::ai) struct SseDecoder {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseDecoder {
    /// Feed bytes; get every event they complete.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(bytes);
        let mut out = vec![];
        while let Some(i) = self.buf.iter().position(|b| *b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=i).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            if line.is_empty() {
                // An event with no data (a keep-alive like "event: ping") is dropped.
                let event = self.event.take();
                if !self.data.is_empty() {
                    out.push(SseEvent { event, data: std::mem::take(&mut self.data).join("\n") });
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = match line.split_once(':') {
                Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
                None => (line.as_str(), ""),
            };
            match field {
                "event" => self.event = Some(value.to_string()),
                "data" => self.data.push(value.to_string()),
                _ => {}
            }
        }
        out
    }

    /// The last event, when the stream ends without a blank line.
    pub fn finish(&mut self) -> Option<SseEvent> {
        let rest = std::mem::take(&mut self.buf);
        let mut out = if rest.is_empty() { vec![] } else { self.push(&[rest.as_slice(), b"\n"].concat()) };
        if !self.data.is_empty() {
            out.push(SseEvent { event: self.event.take(), data: std::mem::take(&mut self.data).join("\n") });
        }
        out.pop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(event: Option<&str>, data: &str) -> SseEvent {
        SseEvent { event: event.map(String::from), data: data.into() }
    }

    #[test]
    fn events_with_crlf_comments_and_multiline_data() {
        let mut d = SseDecoder::default();
        let got = d.push(b": keep-alive\r\nevent: ping\r\ndata: {}\r\n\r\ndata: line one\ndata: line two\n\n");
        assert_eq!(got, [ev(Some("ping"), "{}"), ev(None, "line one\nline two")]);
    }

    #[test]
    fn an_event_split_across_chunks() {
        let mut d = SseDecoder::default();
        let text = "event: content_block_delta\ndata: {\"text\":\"Grüße\"}\n\ndata: [DONE]\n\n";
        let mut got = vec![];
        // Seven-byte pieces split the event, its lines and the "ü" (two bytes in UTF-8).
        for piece in text.as_bytes().chunks(7) {
            got.extend(d.push(piece));
        }
        assert_eq!(got, [ev(Some("content_block_delta"), "{\"text\":\"Grüße\"}"), ev(None, "[DONE]")]);
    }

    #[test]
    fn an_event_line_without_data_is_dropped() {
        let mut d = SseDecoder::default();
        assert_eq!(d.push(b"event: ping\n\ndata: x\n\n"), [ev(None, "x")]);
    }

    #[test]
    fn a_last_event_without_a_blank_line() {
        let mut d = SseDecoder::default();
        assert!(d.push(b"data: tail").is_empty());
        assert_eq!(d.finish(), Some(ev(None, "tail")));
        assert_eq!(d.finish(), None);
    }
}
