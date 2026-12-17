//! Byte offsets inside the server, LSP UTF-16 positions at the boundary.
use serde_json::{Value, json};

#[derive(Default, Clone)]
pub struct Lines {
    starts: Vec<u32>,
}

impl Lines {
    pub fn new(text: &str) -> Self {
        let mut starts = Vec::with_capacity(text.len() / 32 + 1);
        starts.push(0);
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i as u32 + 1);
            }
        }
        Self { starts }
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }

    pub fn line_of(&self, offset: u32) -> usize {
        match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        }
    }

    pub fn start(&self, line: usize) -> u32 {
        self.starts.get(line).copied().unwrap_or(u32::MAX)
    }

    /// The line's text without its line ending.
    pub fn text<'a>(&self, text: &'a str, line: usize) -> &'a str {
        let start = self.start(line) as usize;
        if start > text.len() {
            return "";
        }
        let end = self
            .starts
            .get(line + 1)
            .map_or(text.len(), |&e| e as usize - 1);
        text[start..end.max(start)].trim_end_matches('\r')
    }

    pub fn position(&self, text: &str, offset: u32) -> (u32, u32) {
        let offset = (offset as usize).min(text.len()) as u32;
        let line = self.line_of(offset);
        let start = self.starts[line] as usize;
        let mut end = offset as usize;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let slice = &text[start..end];
        let col = if slice.is_ascii() {
            slice.len()
        } else {
            slice.chars().map(char::len_utf16).sum()
        };
        (line as u32, col as u32)
    }

    pub fn offset(&self, text: &str, line: u32, character: u32) -> u32 {
        let Some(&start) = self.starts.get(line as usize) else {
            return text.len() as u32;
        };
        let end = self
            .starts
            .get(line as usize + 1)
            .map_or(text.len(), |&e| e as usize);
        let mut units = 0u32;
        for (i, c) in text[start as usize..end].char_indices() {
            if units >= character || c == '\n' || c == '\r' {
                return start + i as u32;
            }
            units += c.len_utf16() as u32;
        }
        end as u32
    }

    pub fn range(&self, text: &str, start: u32, end: u32) -> Value {
        let (sl, sc) = self.position(text, start);
        let (el, ec) = self.position(text, end);
        json!({"start":{"line":sl,"character":sc},"end":{"line":el,"character":ec}})
    }
}

pub fn pos(params: &Value) -> Option<(u32, u32)> {
    let p = &params["position"];
    Some((p["line"].as_u64()? as u32, p["character"].as_u64()? as u32))
}

pub fn range_of(value: &Value) -> Option<((u32, u32), (u32, u32))> {
    let s = &value["start"];
    let e = &value["end"];
    Some((
        (s["line"].as_u64()? as u32, s["character"].as_u64()? as u32),
        (e["line"].as_u64()? as u32, e["character"].as_u64()? as u32),
    ))
}
