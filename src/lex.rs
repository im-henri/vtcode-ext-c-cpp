//! A forgiving C/C++ lexer. Code, directive lines and comments are kept apart
//! so the parser never sees preprocessor text.
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum K {
    Ident,
    Number,
    Str,
    Char,
    Punct,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Tok {
    pub kind: K,
    pub start: u32,
    pub end: u32,
}

impl Tok {
    #[inline]
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start as usize..self.end as usize]
    }
    #[inline]
    pub fn is(&self, src: &str, s: &str) -> bool {
        self.text(src) == s
    }
    #[inline]
    pub fn ident(&self) -> bool {
        self.kind == K::Ident
    }
}

#[derive(Clone, Debug)]
pub struct Directive {
    pub start: u32,
    pub end: u32,
    /// Tokens after `#`, indexes into `Lexed::pp`.
    pub toks: Range<usize>,
}

#[derive(Default)]
pub struct Lexed {
    pub toks: Vec<Tok>,
    pub pp: Vec<Tok>,
    pub directives: Vec<Directive>,
    pub comments: Vec<(u32, u32)>,
    pub errors: Vec<(u32, u32, &'static str)>,
}

/// Bytes of identifiers.
const WORD: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = 0;
    while b < 256 {
        let c = b as u8;
        table[b] = c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80;
        b += 1;
    }
    table
};

#[inline]
fn ident_start(b: u8) -> bool {
    WORD[b as usize] && !b.is_ascii_digit()
}
#[inline]
fn ident_char(b: u8) -> bool {
    WORD[b as usize]
}

struct Lexer<'a> {
    s: &'a [u8],
    i: usize,
    out: Lexed,
    line_start: bool,
}

impl<'a> Lexer<'a> {
    fn peek(&self, k: usize) -> u8 {
        *self.s.get(self.i + k).unwrap_or(&0)
    }

    /// Skip a backslash-newline pair. Returns true when one was skipped.
    fn splice(&mut self) -> bool {
        if self.peek(0) == b'\\' {
            if self.peek(1) == b'\n' {
                self.i += 2;
                return true;
            }
            if self.peek(1) == b'\r' && self.peek(2) == b'\n' {
                self.i += 3;
                return true;
            }
        }
        false
    }

    fn block_comment(&mut self) {
        let start = self.i;
        self.i += 2;
        loop {
            if self.i + 1 >= self.s.len() {
                self.i = self.s.len();
                self.out
                    .errors
                    .push((start as u32, start as u32 + 2, "Unterminated comment"));
                break;
            }
            // Either byte of the end can be here; anything else skips two.
            match self.s[self.i + 1] {
                b'/' if self.s[self.i] == b'*' => {
                    self.i += 2;
                    break;
                }
                b'*' => self.i += 1,
                _ => self.i += 2,
            }
        }
        self.out.comments.push((start as u32, self.i as u32));
    }

    fn line_comment(&mut self) {
        let start = self.i;
        while let Some(&b) = self.s.get(self.i) {
            if b == b'\n' {
                break;
            }
            if b != b'\\' || !self.splice() {
                self.i += 1;
            }
        }
        let mut end = self.i;
        if end > start && self.s[end - 1] == b'\r' {
            end -= 1;
        }
        self.out.comments.push((start as u32, end as u32));
    }

    /// Skip whitespace and comments. In a directive, a newline ends it.
    fn trivia(&mut self, directive: bool) -> bool {
        loop {
            if self.splice() {
                continue;
            }
            match self.peek(0) {
                b'\n' => {
                    if directive {
                        return true;
                    }
                    self.line_start = true;
                    self.i += 1;
                }
                b' ' | b'\t' | b'\r' | 0x0b | 0x0c => self.i += 1,
                b'/' if self.peek(1) == b'*' => self.block_comment(),
                b'/' if self.peek(1) == b'/' => self.line_comment(),
                0 if self.i >= self.s.len() => return true,
                _ => return false,
            }
        }
    }

    fn quoted(&mut self, quote: u8, kind: K, start: usize) -> Tok {
        self.i += 1;
        loop {
            match self.peek(0) {
                b'\\' => {
                    self.i += if self.peek(1) == b'\r' && self.peek(2) == b'\n' {
                        3
                    } else if self.i + 1 < self.s.len() {
                        2
                    } else {
                        1
                    };
                }
                b'\n' | 0 if self.peek(0) == b'\n' || self.i >= self.s.len() => {
                    self.out.errors.push((
                        start as u32,
                        self.i as u32,
                        if quote == b'"' {
                            "Missing terminating \" character"
                        } else {
                            "Missing terminating ' character"
                        },
                    ));
                    break;
                }
                c if c == quote => {
                    self.i += 1;
                    break;
                }
                _ => self.i += 1,
            }
        }
        // User-defined literal suffix.
        while self.i < self.s.len() && ident_char(self.s[self.i]) {
            self.i += 1;
        }
        Tok {
            kind,
            start: start as u32,
            end: self.i as u32,
        }
    }

    fn raw_string(&mut self, start: usize) -> Tok {
        // At the opening quote.
        self.i += 1;
        let delim_start = self.i;
        while self.i < self.s.len() && self.s[self.i] != b'(' && self.i - delim_start <= 16 {
            self.i += 1;
        }
        let delim = &self.s[delim_start..self.i.min(self.s.len())];
        let mut close = Vec::with_capacity(delim.len() + 2);
        close.push(b')');
        close.extend_from_slice(delim);
        close.push(b'"');
        self.i += 1;
        match self.s[self.i.min(self.s.len())..]
            .windows(close.len())
            .position(|w| w == close.as_slice())
        {
            Some(p) => self.i += p + close.len(),
            None => {
                self.out
                    .errors
                    .push((start as u32, start as u32 + 2, "Unterminated raw string"));
                self.i = self.s.len();
            }
        }
        while self.i < self.s.len() && ident_char(self.s[self.i]) {
            self.i += 1;
        }
        Tok {
            kind: K::Str,
            start: start as u32,
            end: self.i as u32,
        }
    }

    fn number(&mut self, start: usize) -> Tok {
        self.i += 1;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if (c == b'+' || c == b'-')
                && matches!(self.s[self.i - 1], b'e' | b'E' | b'p' | b'P')
                && !(self.s[start] == b'0'
                    && matches!(self.s.get(start + 1), Some(b'x' | b'X'))
                    && matches!(self.s[self.i - 1], b'e' | b'E'))
            {
                self.i += 1;
            } else if c == b'\''
                && self
                    .s
                    .get(self.i + 1)
                    .is_some_and(|n| n.is_ascii_alphanumeric())
            {
                self.i += 1;
            } else if ident_char(c) || c == b'.' {
                self.i += 1;
            } else {
                break;
            }
        }
        Tok {
            kind: K::Number,
            start: start as u32,
            end: self.i as u32,
        }
    }

    fn punct(&mut self, start: usize) -> Tok {
        let rest = &self.s[self.i..];
        // `>>` is split so template argument lists close one at a time.
        let mut len = match (rest[0], self.peek(1), self.peek(2)) {
            (b'<', b'=', b'>')
            | (b'-', b'>', b'*')
            | (b'.', b'.', b'.')
            | (b'<', b'<', b'=')
            | (b'%', b':', b'%') => 3,
            (b':', b':', _)
            | (b'-', b'>' | b'-' | b'=', _)
            | (b'+', b'+' | b'=', _)
            | (b'<', b'<' | b'=' | b':', _)
            | (b'>' | b'=' | b'!' | b'*' | b'/' | b'%' | b'^', b'=', _)
            | (b'&', b'&' | b'=', _)
            | (b'|', b'|' | b'=', _)
            | (b'.', b'*', _)
            | (b'#', b'#', _) => 2,
            _ => 1,
        };
        // A non-ASCII byte here is not punctuation; keep UTF-8 boundaries.
        if rest[0] >= 0x80 {
            len = 1;
            while self.i + len < self.s.len() && (self.s[self.i + len] & 0xC0) == 0x80 {
                len += 1;
            }
        }
        self.i += len;
        Tok {
            kind: if rest[0].is_ascii() {
                K::Punct
            } else {
                K::Other
            },
            start: start as u32,
            end: self.i as u32,
        }
    }

    /// Lex one token at the current position (after trivia).
    fn token(&mut self, header_name: bool) -> Tok {
        let start = self.i;
        let c = self.peek(0);
        if header_name && c == b'<' {
            let mut j = self.i + 1;
            while j < self.s.len() && self.s[j] != b'>' && self.s[j] != b'\n' {
                j += 1;
            }
            if j < self.s.len() && self.s[j] == b'>' {
                self.i = j + 1;
                return Tok {
                    kind: K::Str,
                    start: start as u32,
                    end: self.i as u32,
                };
            }
        }
        if ident_start(c) {
            let mut j = self.i;
            while j < self.s.len() && ident_char(self.s[j]) {
                j += 1;
            }
            let word = &self.s[self.i..j];
            let next = self.s.get(j).copied().unwrap_or(0);
            let prefix = matches!(word, b"L" | b"u" | b"U" | b"u8");
            let raw = matches!(word, b"R" | b"LR" | b"uR" | b"UR" | b"u8R");
            if next == b'"' && raw {
                self.i = j;
                return self.raw_string(start);
            }
            if next == b'"' && prefix {
                self.i = j;
                return self.quoted(b'"', K::Str, start);
            }
            if next == b'\'' && prefix {
                self.i = j;
                return self.quoted(b'\'', K::Char, start);
            }
            self.i = j;
            return Tok {
                kind: K::Ident,
                start: start as u32,
                end: j as u32,
            };
        }
        if c.is_ascii_digit() || (c == b'.' && self.peek(1).is_ascii_digit()) {
            return self.number(start);
        }
        match c {
            b'"' => self.quoted(b'"', K::Str, start),
            b'\'' => self.quoted(b'\'', K::Char, start),
            _ => self.punct(start),
        }
    }

    fn directive(&mut self) {
        let start = self.i;
        self.i += 1; // '#'
        let first = self.out.pp.len();
        let mut count = 0;
        let mut header = false;
        loop {
            if self.trivia(true) {
                break;
            }
            let tok = self.token(header);
            header = count == 0
                && tok.kind == K::Ident
                && matches!(
                    &self.s[tok.start as usize..tok.end as usize],
                    b"include" | b"include_next" | b"import"
                );
            self.out.pp.push(tok);
            count += 1;
        }
        let mut end = self.i;
        if end > start && self.s.get(end - 1) == Some(&b'\r') {
            end -= 1;
        }
        self.out.directives.push(Directive {
            start: start as u32,
            end: end as u32,
            toks: first..self.out.pp.len(),
        });
    }

    fn run(mut self) -> Lexed {
        self.line_start = true;
        // Skip a UTF-8 byte order mark.
        if self.s.starts_with(&[0xEF, 0xBB, 0xBF]) {
            self.i = 3;
        }
        loop {
            if self.trivia(false) {
                break;
            }
            if self.line_start
                && (self.peek(0) == b'#' || (self.peek(0) == b'%' && self.peek(1) == b':'))
            {
                if self.peek(0) == b'%' {
                    self.i += 1;
                }
                self.line_start = false;
                self.directive();
                continue;
            }
            self.line_start = false;
            let tok = self.token(false);
            self.out.toks.push(tok);
        }
        self.out
    }
}

pub fn lex(src: &str) -> Lexed {
    Lexer {
        s: src.as_bytes(),
        i: 0,
        out: Lexed {
            toks: Vec::with_capacity(src.len() / 5),
            ..Default::default()
        },
        line_start: true,
    }
    .run()
}

/// Concatenate the text of a token run with single spaces where the source
/// had whitespace, joining punctuation tightly where natural.
pub fn spell(src: &str, toks: &[Tok]) -> String {
    let mut out = String::new();
    let word = |x: &str| {
        x.bytes()
            .next()
            .is_some_and(|b| ident_char(b) || b.is_ascii_digit() || b == b'"' || b == b'\'')
    };
    let mut prev: Option<&str> = None;
    for t in toks {
        let text = t.text(src);
        if let Some(p) = prev
            && ((word(text)
                && (word(p) || matches!(p, ">" | "*" | "&" | "&&" | ")" | "]" | "...")))
                || p == ","
                || text == "="
                || p == "="
                || (text == "{" && p != "(")
                || (text == ":" && p != ":")
                || p == "?"
                || text == "?")
        {
            out.push(' ');
        }
        out.push_str(text);
        prev = Some(text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lexes_core_forms() {
        let src = "#include <a/b.h>\nint x = 0x1'0p+3; // hi\nauto s = u8R\"x(a)\")x\"; vector<vector<int>> v;\n#define F(a) \\\n  a+1\nchar c = '\\'';";
        let l = lex(src);
        assert_eq!(l.directives.len(), 2);
        assert_eq!(l.pp[1].text(src), "<a/b.h>");
        let texts: Vec<_> = l.toks.iter().map(|t| t.text(src)).collect();
        assert!(texts.contains(&"0x1'0p+3"));
        assert!(texts.contains(&"u8R\"x(a)\")x\""));
        assert_eq!(texts.iter().filter(|t| **t == ">").count(), 2);
        assert!(texts.contains(&"'\\''"));
        assert_eq!(l.comments.len(), 1);
        let d = &l.directives[1];
        assert_eq!(l.pp[d.toks.clone()].last().unwrap().text(src), "1");
        assert!(l.errors.is_empty());
    }
}
