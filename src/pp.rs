//! Preprocessor structure without full expansion: includes, macros and
//! conditional groups. Conditions are evaluated three-valued so that only
//! provably dead code is dimmed. Unknown branches stay visible.
use crate::fast::HashMap;
use crate::lex::{Directive, K, Lexed, Tok};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Live {
    Dead,
    Maybe,
    Active,
}

#[derive(Clone, Debug)]
pub struct Include {
    pub path: String,
    pub angled: bool,
    /// The header-name token including its delimiters.
    pub span: (u32, u32),
    pub dir: u32,
    pub live: Live,
}

#[derive(Clone, Debug)]
pub struct Macro {
    pub name: (u32, u32),
    pub params: Option<Vec<String>>,
    pub variadic: bool,
    /// Replacement tokens, indexes into the document's directive tokens.
    pub body: std::ops::Range<usize>,
    pub dir: u32,
    pub live: Live,
    pub guard: bool,
}

#[derive(Clone, Debug)]
pub struct Branch {
    pub dir: u32,
    /// Byte range of the branch body (after its directive, before the next).
    pub body: (u32, u32),
    pub live: Live,
    pub included: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Group {
    pub branches: Vec<Branch>,
    pub end: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pragma {
    Once,
    Region,
    EndRegion,
}

#[derive(Default)]
pub struct Pre {
    pub includes: Vec<Include>,
    pub macros: Vec<Macro>,
    pub groups: Vec<Group>,
    /// Provably inactive byte ranges.
    pub inactive: Vec<(u32, u32)>,
    /// Ranges removed from the structural parse (inactive plus discarded
    /// alternatives of unknown conditions).
    pub excluded: Vec<(u32, u32)>,
    pub pragmas: Vec<(u32, Pragma)>,
    pub errors: Vec<(u32, u32, String, u8)>,
}

/// Facts about the build the file is compiled in.
#[derive(Default, Clone)]
pub struct Env {
    pub cpp: bool,
    /// Command-line defines: name -> value. `None` value means `-U`.
    pub defines: Rc<HashMap<String, Option<String>>>,
    /// Macros defined elsewhere whose bodies close and open braces.
    pub brace_macros: Rc<HashMap<Box<str>, (u8, u8)>>,
}

pub fn directive_name<'a>(src: &'a str, pp: &[Tok], d: &Directive) -> &'a str {
    pp.get(d.toks.start)
        .filter(|_| !d.toks.is_empty())
        .map_or("", |t| t.text(src))
}

struct Frame {
    group: usize,
    parent: Live,
    taken: bool,
    maybe_seen: bool,
    else_seen: bool,
    /// Macros (un)defined in the current unknown branch. They are certain
    /// inside it and unknown once it closes.
    touched: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Defined {
    Yes(Option<usize>),
    No,
    Unknown,
}

struct Eval<'a> {
    src: &'a str,
    pp: &'a [Tok],
    env: &'a Env,
    file: &'a HashMap<&'a str, Defined>,
    macros: &'a [Macro],
    toks: &'a [Tok],
    i: usize,
    depth: u32,
}

type V = Option<i64>;

impl<'a> Eval<'a> {
    fn peek(&self) -> &'a str {
        self.toks.get(self.i).map_or("", |t| t.text(self.src))
    }
    fn peek_tok(&self) -> Option<&'a Tok> {
        self.toks.get(self.i)
    }
    fn bump(&mut self) -> &'a str {
        let t = self.peek();
        self.i += 1;
        t
    }

    fn defined(&self, name: &str) -> Defined {
        if let Some(d) = self.file.get(name) {
            return *d;
        }
        if let Some(v) = self.env.defines.get(name) {
            return if v.is_some() {
                Defined::Yes(None)
            } else {
                Defined::No
            };
        }
        match name {
            "__cplusplus" => {
                if self.env.cpp {
                    Defined::Yes(None)
                } else {
                    Defined::No
                }
            }
            "__STDC_HOSTED__" | "__FILE__" | "__LINE__" | "__DATE__" | "__TIME__"
            | "__COUNTER__" => Defined::Yes(None),
            _ => Defined::Unknown,
        }
    }

    fn ident_value(&mut self, name: &str) -> V {
        if self.env.cpp && (name == "true" || name == "false") {
            return Some((name == "true") as i64);
        }
        if name == "__cplusplus" {
            return self.env.cpp.then_some(201703).or(Some(0));
        }
        if name == "__STDC_HOSTED__" {
            return Some(1);
        }
        if name == "__STDC_VERSION__" && !self.env.cpp {
            return Some(201710);
        }
        if let Some(Some(v)) = self.env.defines.get(name)
            && self.file.get(name).is_none()
        {
            return parse_int(v.trim()).or(if v.is_empty() { Some(1) } else { None });
        }
        match self.defined(name) {
            Defined::No => Some(0),
            Defined::Yes(Some(m)) if self.depth < 8 => {
                let mac = &self.macros[m];
                if mac.params.is_some() {
                    return None;
                }
                let body = &self.pp[mac.body.clone()];
                if body.is_empty() {
                    return None;
                }
                let mut sub = Eval {
                    toks: body,
                    i: 0,
                    depth: self.depth + 1,
                    ..*self
                };
                let v = sub.expr();
                if sub.i == body.len() { v } else { None }
            }
            _ => None,
        }
    }

    fn primary(&mut self) -> V {
        let Some(tok) = self.peek_tok() else {
            return None;
        };
        let text = tok.text(self.src);
        match tok.kind {
            K::Number => {
                self.i += 1;
                parse_int(text)
            }
            K::Char => {
                self.i += 1;
                char_value(text)
            }
            K::Ident if text == "defined" => {
                self.i += 1;
                let paren = self.peek() == "(";
                if paren {
                    self.i += 1;
                }
                let name = self.bump();
                if paren && self.peek() == ")" {
                    self.i += 1;
                }
                match self.defined(name) {
                    Defined::Yes(_) => Some(1),
                    Defined::No => Some(0),
                    Defined::Unknown => None,
                }
            }
            K::Ident if text.starts_with("__has_") => {
                self.i += 1;
                if self.peek() == "(" {
                    self.skip_parens();
                }
                None
            }
            K::Ident => {
                self.i += 1;
                if self.peek() == "(" {
                    self.skip_parens();
                    return None;
                }
                self.ident_value(text)
            }
            _ if text == "(" => {
                self.i += 1;
                let v = self.expr();
                if self.peek() == ")" {
                    self.i += 1;
                }
                v
            }
            _ => {
                self.i += 1;
                None
            }
        }
    }

    fn skip_parens(&mut self) {
        let mut depth = 0;
        while let Some(t) = self.peek_tok() {
            let s = t.text(self.src);
            self.i += 1;
            if s == "(" {
                depth += 1;
            } else if s == ")" {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
    }

    fn unary(&mut self) -> V {
        match self.peek() {
            "!" => {
                self.i += 1;
                self.unary().map(|v| (v == 0) as i64)
            }
            "-" => {
                self.i += 1;
                self.unary().map(i64::wrapping_neg)
            }
            "+" => {
                self.i += 1;
                self.unary()
            }
            "~" => {
                self.i += 1;
                self.unary().map(|v| !v)
            }
            _ => self.primary(),
        }
    }

    /// Two adjacent `>` tokens form a shift operator here.
    fn op(&self) -> &'a str {
        let t = self.peek();
        if t == ">"
            && let (Some(a), Some(b)) = (self.toks.get(self.i), self.toks.get(self.i + 1))
            && a.end == b.start
            && b.text(self.src) == ">"
        {
            return ">>";
        }
        t
    }

    fn binary(&mut self, min: u8) -> V {
        let mut lhs = self.unary();
        loop {
            let op = self.op();
            let prec = match op {
                "*" | "/" | "%" => 10,
                "+" | "-" => 9,
                "<<" | ">>" => 8,
                "<" | ">" | "<=" | ">=" => 7,
                "==" | "!=" => 6,
                "&" => 5,
                "^" => 4,
                "|" => 3,
                "&&" => 2,
                "||" => 1,
                _ => return lhs,
            };
            if prec < min {
                return lhs;
            }
            self.i += if op == ">>" { 2 } else { 1 };
            let rhs = self.binary(prec + 1);
            lhs = match op {
                "&&" => match (lhs, rhs) {
                    (Some(0), _) | (_, Some(0)) => Some(0),
                    (Some(_), Some(_)) => Some(1),
                    _ => None,
                },
                "||" => match (lhs, rhs) {
                    (Some(a), _) if a != 0 => Some(1),
                    (_, Some(b)) if b != 0 => Some(1),
                    (Some(_), Some(_)) => Some(0),
                    _ => None,
                },
                _ => match (lhs, rhs) {
                    (Some(a), Some(b)) => match op {
                        "*" => Some(a.wrapping_mul(b)),
                        "/" => (b != 0).then(|| a.wrapping_div(b)),
                        "%" => (b != 0).then(|| a.wrapping_rem(b)),
                        "+" => Some(a.wrapping_add(b)),
                        "-" => Some(a.wrapping_sub(b)),
                        "<<" => Some(a.wrapping_shl(b as u32)),
                        ">>" => Some(a.wrapping_shr(b as u32)),
                        "<" => Some((a < b) as i64),
                        ">" => Some((a > b) as i64),
                        "<=" => Some((a <= b) as i64),
                        ">=" => Some((a >= b) as i64),
                        "==" => Some((a == b) as i64),
                        "!=" => Some((a != b) as i64),
                        "&" => Some(a & b),
                        "^" => Some(a ^ b),
                        "|" => Some(a | b),
                        _ => None,
                    },
                    _ => None,
                },
            };
        }
    }

    fn expr(&mut self) -> V {
        let cond = self.binary(1);
        if self.peek() == "?" {
            self.i += 1;
            let a = self.expr();
            if self.peek() == ":" {
                self.i += 1;
            }
            let b = self.expr();
            return match cond {
                Some(0) => b,
                Some(_) => a,
                None if a == b => a,
                None => None,
            };
        }
        cond
    }
}

pub fn parse_int(text: &str) -> Option<i64> {
    let t = text.replace('\'', "");
    let t = t.trim_end_matches(['u', 'U', 'l', 'L', 'z', 'Z']);
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).ok().map(|v| v as i64);
    }
    if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return u64::from_str_radix(b, 2).ok().map(|v| v as i64);
    }
    if t.len() > 1 && t.starts_with('0') && t.bytes().all(|b| b.is_ascii_digit()) {
        return u64::from_str_radix(&t[1..], 8).ok().map(|v| v as i64);
    }
    t.parse::<u64>().ok().map(|v| v as i64)
}

fn char_value(text: &str) -> Option<i64> {
    let inner = text.strip_prefix('\'')?.strip_suffix('\'')?;
    let mut chars = inner.chars();
    match (chars.next()?, chars.next()) {
        ('\\', Some(c)) => Some(match c {
            'n' => 10,
            't' => 9,
            'r' => 13,
            '0' => 0,
            '\\' => 92,
            '\'' => 39,
            'a' => 7,
            'b' => 8,
            'f' => 12,
            'v' => 11,
            _ => return None,
        }),
        (c, None) => Some(c as i64),
        _ => None,
    }
}

/// Choose which unknown alternatives take part in the structural parse.
/// Balanced alternatives are all kept. Otherwise one alternative per group
/// is kept, preferring choices that leave the whole file balanced, so an
/// opening brace in one group finds its closing brace in a later one.
fn choose_alternatives(src: &str, toks: &[Tok], groups: &mut [Group]) {
    let mut prefix = Vec::with_capacity(toks.len() + 1);
    let mut acc = 0i32;
    prefix.push(0);
    for t in toks {
        if t.kind == K::Punct {
            match t.text(src) {
                "{" | "(" => acc += 1,
                "}" | ")" => acc -= 1,
                _ => {}
            }
        }
        prefix.push(acc);
    }
    let raw = |r: (u32, u32)| {
        let a = toks.partition_point(|t| t.start < r.0);
        let b = toks.partition_point(|t| t.start < r.1);
        prefix[b] - prefix[a]
    };
    // Excluded ranges with the delta their exclusion removed.
    let mut removed: Vec<((u32, u32), i32)> = Vec::new();
    let effective = |r: (u32, u32), removed: &[((u32, u32), i32)]| {
        raw(r)
            - removed
                .iter()
                .filter(|(x, _)| x.0 >= r.0 && x.1 <= r.1)
                .map(|(_, d)| d)
                .sum::<i32>()
    };
    // (group, options as (branch or NONE, delta), chosen option)
    let mut adjustable: Vec<(usize, Vec<(usize, i32)>, usize)> = Vec::new();
    for gi in (0..groups.len()).rev() {
        let g = &mut groups[gi];
        let maybes: Vec<usize> = (0..g.branches.len())
            .filter(|&i| g.branches[i].live == Live::Maybe)
            .collect();
        if maybes.is_empty() {
            for b in &g.branches {
                if !b.included {
                    let d = effective(b.body, &removed);
                    removed.push((b.body, d));
                }
            }
            continue;
        }
        let deltas: Vec<i32> = maybes
            .iter()
            .map(|&i| effective(g.branches[i].body, &removed))
            .collect();
        if deltas.iter().all(|&d| d == 0) {
            continue;
        }
        let options: Vec<(usize, i32)> = if maybes.len() == 1 {
            vec![(maybes[0], deltas[0]), (usize::MAX, 0)]
        } else {
            maybes.iter().copied().zip(deltas.iter().copied()).collect()
        };
        for (k, &i) in maybes.iter().enumerate() {
            if k > 0 {
                g.branches[i].included = false;
                removed.push((g.branches[i].body, deltas[k]));
            }
        }
        adjustable.push((gi, options, 0));
    }
    for b in groups.iter().flat_map(|g| &g.branches) {
        if b.live == Live::Dead {
            let d = effective(b.body, &removed);
            removed.push((b.body, d));
        }
    }
    let mut total = prefix[toks.len()] - removed.iter().map(|(_, d)| d).sum::<i32>();
    for _ in 0..64 {
        if total == 0 {
            break;
        }
        let mut best: Option<(usize, usize, i32)> = None;
        for (ai, (_, options, chosen)) in adjustable.iter().enumerate() {
            let current = options[*chosen].1;
            for (oi, &(_, d)) in options.iter().enumerate() {
                let next = total - current + d;
                if next.abs() < best.map_or(total.abs(), |b| b.2.abs()) {
                    best = Some((ai, oi, next));
                }
            }
        }
        let Some((ai, oi, next)) = best else { break };
        let (gi, options, chosen) = &mut adjustable[ai];
        for &(b, _) in options.iter() {
            if b != usize::MAX {
                groups[*gi].branches[b].included = false;
            }
        }
        if options[oi].0 != usize::MAX {
            groups[*gi].branches[options[oi].0].included = true;
        }
        *chosen = oi;
        total = next;
    }
}

pub fn analyze(src: &str, lexed: &Lexed, env: &Env) -> Pre {
    let mut pre = Pre::default();
    let pp = &lexed.pp;
    let mut file: HashMap<&str, Defined> = HashMap::default();
    let mut names: Vec<&str> = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut live = Live::Active;
    // A leading `#ifndef X` / `#define X` pair is an include guard.
    let mut guard_candidate: Option<&str> = None;
    let mut seen_code_before_guard = false;
    let first_code = lexed.toks.first().map_or(u32::MAX, |t| t.start);

    let close_branch = |pre: &mut Pre, stack: &[Frame], at: u32| {
        if let Some(f) = stack.last()
            && let Some(b) = pre.groups[f.group].branches.last_mut()
        {
            b.body.1 = at;
        }
    };

    for (di, d) in lexed.directives.iter().enumerate() {
        let di = di as u32;
        let toks = &pp[d.toks.clone()];
        let name = toks.first().map_or("", |t| t.text(src));
        let args = toks.get(1..).unwrap_or(&[]);
        if d.start > first_code {
            seen_code_before_guard = true;
        }
        match name {
            "if" | "ifdef" | "ifndef" => {
                let cond = match name {
                    "if" => {
                        let mut e = Eval {
                            src,
                            pp,
                            env,
                            file: &file,
                            macros: &pre.macros,
                            toks: args,
                            i: 0,
                            depth: 0,
                        };
                        let v = e.expr();
                        // Preserve `#if 0`-style certainty only for parsed input.
                        if e.i < args.len() {
                            None
                        } else {
                            v.map(|v| v != 0)
                        }
                    }
                    _ => {
                        let n = args.first().map_or("", |t| t.text(src));
                        let e = Eval {
                            src,
                            pp,
                            env,
                            file: &file,
                            macros: &pre.macros,
                            toks: args,
                            i: 0,
                            depth: 0,
                        };
                        let guard = name == "ifndef"
                            && stack.is_empty()
                            && !seen_code_before_guard
                            && lexed.directives.get(di as usize + 1).is_some_and(|next| {
                                let t = &pp[next.toks.clone()];
                                t.len() >= 2
                                    && t[0].text(src) == "define"
                                    && args.first().is_some_and(|a| a.text(src) == t[1].text(src))
                            });
                        if guard {
                            guard_candidate = Some(n);
                        }
                        match e.defined(n) {
                            Defined::Yes(_) => Some(name == "ifdef"),
                            Defined::No => Some(name == "ifndef"),
                            // An include guard is taken on first inclusion.
                            Defined::Unknown if guard => Some(true),
                            Defined::Unknown => None,
                        }
                    }
                };
                let own = match cond {
                    Some(true) => Live::Active,
                    Some(false) => Live::Dead,
                    None => Live::Maybe,
                };
                let blive = live.min(own);
                pre.groups.push(Group {
                    branches: vec![Branch {
                        dir: di,
                        body: (d.end, d.end),
                        live: blive,
                        included: blive != Live::Dead,
                    }],
                    end: None,
                });
                stack.push(Frame {
                    group: pre.groups.len() - 1,
                    parent: live,
                    taken: cond == Some(true),
                    maybe_seen: cond.is_none(),
                    else_seen: false,
                    touched: Vec::new(),
                });
                live = blive;
            }
            "elif" | "elifdef" | "elifndef" | "else" => {
                close_branch(&mut pre, &stack, d.start);
                forget(&mut stack, &mut file, &names);
                let Some(frame) = stack.last_mut() else {
                    pre.errors
                        .push((d.start, d.end, format!("#{name} without #if"), 1));
                    continue;
                };
                if frame.else_seen {
                    pre.errors
                        .push((d.start, d.end, format!("#{name} after #else"), 1));
                }
                let cond = if frame.taken {
                    Some(false)
                } else if name == "else" {
                    frame.else_seen = true;
                    if frame.maybe_seen { None } else { Some(true) }
                } else if name == "elif" {
                    let mut e = Eval {
                        src,
                        pp,
                        env,
                        file: &file,
                        macros: &pre.macros,
                        toks: args,
                        i: 0,
                        depth: 0,
                    };
                    let v = e.expr();
                    if e.i < args.len() {
                        None
                    } else {
                        v.map(|v| v != 0)
                    }
                } else {
                    let n = args.first().map_or("", |t| t.text(src));
                    let e = Eval {
                        src,
                        pp,
                        env,
                        file: &file,
                        macros: &pre.macros,
                        toks: args,
                        i: 0,
                        depth: 0,
                    };
                    match e.defined(n) {
                        Defined::Yes(_) => Some(name == "elifdef"),
                        Defined::No => Some(name == "elifndef"),
                        Defined::Unknown => None,
                    }
                };
                // Once an unknown branch was seen, a later "true" one is
                // only possibly taken.
                let cond = match cond {
                    Some(true) if frame.maybe_seen => None,
                    c => c,
                };
                frame.taken |= cond == Some(true);
                frame.maybe_seen |= cond.is_none();
                let own = match cond {
                    Some(true) => Live::Active,
                    Some(false) => Live::Dead,
                    None => Live::Maybe,
                };
                let blive = frame.parent.min(own);
                pre.groups[frame.group].branches.push(Branch {
                    dir: di,
                    body: (d.end, d.end),
                    live: blive,
                    included: blive != Live::Dead,
                });
                live = blive;
            }
            "endif" => {
                close_branch(&mut pre, &stack, d.start);
                forget(&mut stack, &mut file, &names);
                let Some(frame) = stack.pop() else {
                    pre.errors
                        .push((d.start, d.end, "#endif without #if".into(), 1));
                    continue;
                };
                pre.groups[frame.group].end = Some(di);
                live = frame.parent;
            }
            "define" => {
                let Some(n) = args.first().filter(|t| t.kind == K::Ident) else {
                    continue;
                };
                let nm = n.text(src);
                let mut params = None;
                let mut variadic = false;
                let mut body_start = d.toks.start + 2;
                if let Some(p) = args.get(1)
                    && p.text(src) == "("
                    && p.start == n.end
                {
                    let mut list = Vec::new();
                    let mut j = 2;
                    while let Some(t) = args.get(j) {
                        let s = t.text(src);
                        j += 1;
                        match s {
                            ")" => break,
                            "," => {}
                            "..." => {
                                variadic = true;
                                list.push("__VA_ARGS__".to_string());
                            }
                            _ if t.kind == K::Ident => list.push(s.to_string()),
                            _ => {}
                        }
                    }
                    params = Some(list);
                    body_start = d.toks.start + 1 + j;
                }
                let guard = guard_candidate == Some(nm) && stack.len() == 1;
                pre.macros.push(Macro {
                    name: (n.start, n.end),
                    params,
                    variadic,
                    body: body_start.min(d.toks.end)..d.toks.end,
                    dir: di,
                    live,
                    guard,
                });
                if guard {
                    guard_candidate = None;
                }
                if live == Live::Dead {
                    continue;
                }
                file.insert(nm, Defined::Yes(Some(pre.macros.len() - 1)));
                if live == Live::Maybe
                    && let Some(f) = stack.last_mut()
                {
                    f.touched.push(names.len());
                }
                names.push(nm);
            }
            "undef" => {
                if let Some(n) = args.first()
                    && live != Live::Dead
                {
                    file.insert(n.text(src), Defined::No);
                    if live == Live::Maybe
                        && let Some(f) = stack.last_mut()
                    {
                        f.touched.push(names.len());
                    }
                    names.push(n.text(src));
                }
            }
            "include" | "include_next" | "import" => {
                if let Some(t) = args.first() {
                    let text = t.text(src);
                    let angled = text.starts_with('<') && text.ends_with('>') && text.len() >= 2;
                    let quoted = t.kind == K::Str
                        && text.starts_with('"')
                        && text.ends_with('"')
                        && text.len() >= 2;
                    if angled || quoted {
                        pre.includes.push(Include {
                            path: text[1..text.len() - 1].to_string(),
                            angled,
                            span: (t.start, t.end),
                            dir: di,
                            live,
                        });
                    }
                }
            }
            "pragma" => {
                let what = args.first().map_or("", |t| t.text(src));
                let kind = match what {
                    "once" => Some(Pragma::Once),
                    "region" => Some(Pragma::Region),
                    "endregion" => Some(Pragma::EndRegion),
                    _ => None,
                };
                if let Some(k) = kind {
                    pre.pragmas.push((di, k));
                }
            }
            "error" if live == Live::Active => {
                pre.errors.push((
                    d.start,
                    d.end,
                    src[d.start as usize..d.end as usize].trim().to_string(),
                    1,
                ));
            }
            "warning" if live == Live::Active => {
                pre.errors.push((
                    d.start,
                    d.end,
                    src[d.start as usize..d.end as usize].trim().to_string(),
                    2,
                ));
            }
            _ => {}
        }
    }
    let eof = src.len() as u32;
    while let Some(frame) = stack.pop() {
        if let Some(b) = pre.groups[frame.group].branches.last_mut() {
            b.body.1 = eof;
        }
        let d = &lexed.directives[pre.groups[frame.group].branches[0].dir as usize];
        pre.errors.push((
            d.start,
            d.end,
            "Unterminated conditional directive".into(),
            1,
        ));
    }
    choose_alternatives(src, &lexed.toks, &mut pre.groups);
    for g in &pre.groups {
        for b in &g.branches {
            if !b.included {
                pre.excluded.push(b.body);
            }
            if b.live == Live::Dead {
                pre.inactive.push(b.body);
            }
        }
    }
    normalize(&mut pre.excluded);
    normalize(&mut pre.inactive);
    pre
}

/// Leaving an unknown branch makes its definitions uncertain again, for
/// the enclosing branch as well.
fn forget<'a>(stack: &mut [Frame], file: &mut HashMap<&'a str, Defined>, names: &[&'a str]) {
    let Some(last) = stack.len().checked_sub(1) else {
        return;
    };
    let touched = std::mem::take(&mut stack[last].touched);
    for &i in &touched {
        file.insert(names[i], Defined::Unknown);
    }
    if last > 0 {
        stack[last - 1].touched.extend(touched);
    }
}

fn normalize(ranges: &mut Vec<(u32, u32)>) {
    ranges.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for &(s, e) in ranges.iter() {
        if let Some(last) = out.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
            continue;
        }
        out.push((s, e));
    }
    *ranges = out;
}

pub fn in_ranges(ranges: &[(u32, u32)], at: u32) -> bool {
    let i = ranges.partition_point(|r| r.1 <= at);
    ranges.get(i).is_some_and(|r| r.0 <= at)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(src: &str, cpp: bool) -> Pre {
        let l = crate::lex::lex(src);
        analyze(
            src,
            &l,
            &Env {
                cpp,
                ..Default::default()
            },
        )
    }
    #[test]
    fn evaluates_known_conditions_only() {
        let src = "#ifndef G\n#define G\n#if 0\nint dead;\n#elif defined(__cplusplus) && G_X\nint maybe;\n#else\nint other;\n#endif\n#define V 3\n#if V > 2\nint live;\n#else\nint gone;\n#endif\n#endif\n";
        let p = run(src, true);
        assert!(p.macros[0].guard);
        let dead = src.find("int dead").unwrap() as u32;
        let gone = src.find("int gone").unwrap() as u32;
        let maybe = src.find("int maybe").unwrap() as u32;
        let live = src.find("int live").unwrap() as u32;
        assert!(in_ranges(&p.inactive, dead));
        assert!(in_ranges(&p.inactive, gone));
        assert!(!in_ranges(&p.inactive, maybe));
        assert!(!in_ranges(&p.inactive, live));
        assert!(p.errors.is_empty());
    }
    #[test]
    fn unbalanced_alternatives_keep_the_first() {
        let src = "#ifdef X\nvoid f() {\n#else\nvoid g() {\n#endif\n}\n";
        let p = run(src, true);
        assert!(!in_ranges(&p.excluded, src.find("void f").unwrap() as u32));
        assert!(in_ranges(&p.excluded, src.find("void g").unwrap() as u32));
        let c = "#ifdef __cplusplus\nextern \"C\" {\n#endif\nint x;\n";
        let p = run(c, false);
        assert!(in_ranges(&p.inactive, c.find("extern").unwrap() as u32));
    }
}
