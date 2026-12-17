//! Macro expansion for hover: object-like and function-like macros with
//! stringizing, token pasting, `__VA_ARGS__` and hide sets.
use crate::lex::{K, Tok};
use crate::parse::Doc;
use crate::resolve::R;
use crate::server::Server;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

#[derive(Clone)]
struct PTok {
    text: String,
    ident: bool,
    hide: Rc<Vec<String>>,
}

struct Def {
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<(String, bool)>,
}

struct Expander<'a> {
    s: &'a Server,
    r: R<'a>,
    id: u32,
    defs: HashMap<String, Option<Rc<Def>>>,
    steps: usize,
}

impl Expander<'_> {
    fn def(&mut self, name: &str) -> Option<Rc<Def>> {
        if let Some(d) = self.defs.get(name) {
            return d.clone();
        }
        let found = self
            .s
            .macros(&self.r, self.id, name)
            .into_iter()
            .next()
            .and_then(|d| {
                let doc = &d.doc;
                let m = doc
                    .pre
                    .macros
                    .iter()
                    .find(|m| m.name.0 == d.decl().name.0)?;
                let body = doc.pp[m.body.clone()]
                    .iter()
                    .map(|t| (t.text(&doc.text).to_string(), t.kind == K::Ident))
                    .collect();
                Some(Rc::new(Def {
                    params: m.params.clone(),
                    variadic: m.variadic,
                    body,
                }))
            });
        self.defs.insert(name.to_string(), found.clone());
        found
    }

    fn expand(&mut self, input: Vec<PTok>) -> Vec<PTok> {
        let mut q: VecDeque<PTok> = input.into();
        let mut out = Vec::new();
        while let Some(t) = q.pop_front() {
            self.steps += 1;
            if self.steps > 20_000 || out.len() > 4_000 {
                out.push(t);
                out.extend(q);
                break;
            }
            if !t.ident || t.hide.contains(&t.text) {
                out.push(t);
                continue;
            }
            let Some(def) = self.def(&t.text) else {
                out.push(t);
                continue;
            };
            let mut hide = (*t.hide).clone();
            hide.push(t.text.clone());
            let hide = Rc::new(hide);
            let expansion = match &def.params {
                None => self.substitute(&def, &[], &hide),
                Some(_) => {
                    if q.front().is_none_or(|n| n.text != "(") {
                        out.push(t);
                        continue;
                    }
                    q.pop_front();
                    let mut args: Vec<Vec<PTok>> = vec![Vec::new()];
                    let mut depth = 0;
                    let mut closed = false;
                    while let Some(a) = q.pop_front() {
                        match a.text.as_str() {
                            "(" => depth += 1,
                            ")" if depth == 0 => {
                                closed = true;
                                break;
                            }
                            ")" => depth -= 1,
                            "," if depth == 0 => {
                                args.push(Vec::new());
                                continue;
                            }
                            _ => {}
                        }
                        args.last_mut().unwrap().push(a);
                    }
                    if !closed {
                        out.push(t);
                        break;
                    }
                    self.substitute(&def, &args, &hide)
                }
            };
            for e in expansion.into_iter().rev() {
                q.push_front(e);
            }
        }
        out
    }

    fn substitute(&mut self, def: &Def, args: &[Vec<PTok>], hide: &Rc<Vec<String>>) -> Vec<PTok> {
        let params = def.params.clone().unwrap_or_default();
        let arg_of = |name: &str| -> Option<Vec<PTok>> {
            if name == "__VA_ARGS__" && def.variadic {
                let n = params.len();
                let mut v = Vec::new();
                for (i, a) in args.iter().enumerate().skip(n) {
                    if i > n {
                        v.push(PTok {
                            text: ",".into(),
                            ident: false,
                            hide: Rc::new(Vec::new()),
                        });
                    }
                    v.extend(a.iter().cloned());
                }
                return Some(v);
            }
            let i = params.iter().position(|p| p == name)?;
            Some(args.get(i).cloned().unwrap_or_default())
        };
        let body = &def.body;
        let mut out: Vec<PTok> = Vec::new();
        let mut i = 0;
        let mut paste_next = false;
        while i < body.len() {
            let (text, ident) = &body[i];
            if text == "#"
                && i + 1 < body.len()
                && def.params.is_some()
                && let Some(a) = arg_of(&body[i + 1].0)
            {
                let s = join(&a);
                out.push(PTok {
                    text: format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
                    ident: false,
                    hide: hide.clone(),
                });
                i += 2;
                continue;
            }
            if text == "##" {
                paste_next = true;
                i += 1;
                continue;
            }
            let next_is_paste = body.get(i + 1).is_some_and(|n| n.0 == "##");
            let mut piece: Vec<PTok> = if *ident {
                match arg_of(text) {
                    Some(a) if paste_next || next_is_paste => a,
                    Some(a) => self.expand(a),
                    None => vec![PTok {
                        text: text.clone(),
                        ident: true,
                        hide: hide.clone(),
                    }],
                }
            } else {
                vec![PTok {
                    text: text.clone(),
                    ident: false,
                    hide: hide.clone(),
                }]
            };
            if paste_next {
                paste_next = false;
                if let (Some(last), false) = (out.last_mut(), piece.is_empty()) {
                    let first = piece.remove(0);
                    last.text.push_str(&first.text);
                    last.ident = last.text.chars().all(|c| c.is_alphanumeric() || c == '_');
                }
            }
            for p in &mut piece {
                if !p.hide.iter().any(|h| hide.contains(h)) {
                    let mut h = (*p.hide).clone();
                    h.extend(hide.iter().cloned());
                    p.hide = Rc::new(h);
                }
            }
            out.extend(piece);
            i += 1;
        }
        out
    }
}

fn join(toks: &[PTok]) -> String {
    let mut s = String::new();
    let mut prev: Option<&PTok> = None;
    for t in toks {
        if let Some(p) = prev {
            let word = |x: &str| {
                x.chars()
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '"')
            };
            let starts_word = t
                .text
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '"');
            if (word(&p.text) && starts_word)
                || p.text == ","
                || matches!(
                    t.text.as_str(),
                    "=" | "=="
                        | "+"
                        | "-"
                        | "*"
                        | "/"
                        | "<<"
                        | ">>"
                        | "&&"
                        | "||"
                        | "?"
                        | ":"
                        | "{"
                )
                || matches!(
                    p.text.as_str(),
                    "=" | "=="
                        | "+"
                        | "*"
                        | "/"
                        | "<<"
                        | ">>"
                        | "&&"
                        | "||"
                        | "?"
                        | ":"
                        | ";"
                        | "{"
                        | "return"
                )
            {
                s.push(' ');
            }
        }
        s.push_str(&t.text);
        prev = Some(t);
    }
    s
}

/// Expansion of the macro invocation starting at `tok`.
pub fn expand_at(s: &Server, id: u32, doc: &Rc<Doc>, tok: Tok) -> Option<String> {
    let mut ex = Expander {
        s,
        r: s.r(),
        id,
        defs: HashMap::new(),
        steps: 0,
    };
    let i = doc.toks.iter().position(|t| t.start == tok.start)?;
    let mut input = vec![PTok {
        text: tok.text(&doc.text).into(),
        ident: true,
        hide: Rc::new(Vec::new()),
    }];
    let def = ex.def(tok.text(&doc.text))?;
    if def.params.is_some() {
        if doc.toks.get(i + 1).map(|t| t.text(&doc.text)) != Some("(") {
            return None;
        }
        let close = doc.pair[i + 1];
        if close == u32::MAX {
            return None;
        }
        for t in &doc.toks[i + 1..=close as usize] {
            input.push(PTok {
                text: t.text(&doc.text).into(),
                ident: t.kind == K::Ident,
                hide: Rc::new(Vec::new()),
            });
        }
    }
    let out = ex.expand(input);
    let text = join(&out);
    if text.is_empty() {
        return Some("/* empty */".into());
    }
    let text: String = text.chars().take(2000).collect();
    Some(text)
}
