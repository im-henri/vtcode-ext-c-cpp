//! The language server: document sync, request dispatch and the shared
//! "what is under the cursor" logic used by every feature.
use crate::fast::{HashMap, HashSet};
use crate::index::{Entry, Index};
use crate::lex::{K, Tok};
use crate::parse::{Doc, Kind, flag};
use crate::resolve::{D, Loc, R, V};
use crate::text::pos;
use serde_json::{Value, json};
use std::rc::Rc;
use vtcode_extension_api::language::{LanguageServer, Look, Update, needs};

#[derive(Default)]
pub struct Server {
    pub ix: Index,
    /// Unparsed live edits: uri -> (version, text).
    pending: HashMap<String, (i32, String)>,
    pub derived: std::cell::RefCell<Option<Derived>>,
    /// Diagnostics of the last checked file: (index revision, file id).
    pub diag_cache: std::cell::RefCell<Option<(u64, u32, Rc<Vec<crate::check::Diag>>)>>,
    /// The host loads other sources only when asked to.
    pub(crate) on_demand: bool,
    /// Searches the host has done for this server, and whether it had to
    /// leave files out.
    pub(crate) searched: HashMap<(Look, String), bool>,
}

/// Identity of a symbol across declarations, definitions and files.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Local(u32, u32),
    Global(char, String),
}

pub fn key_of(d: &D) -> Key {
    let decl = d.decl();
    if d.doc.is_local(decl) || decl.kind == Kind::TemplateParam {
        return Key::Local(d.id, decl.name.0);
    }
    let group = match decl.kind {
        k if k.is_function() && k != Kind::Constructor && k != Kind::Destructor => 'f',
        Kind::Constructor | Kind::Destructor => {
            return Key::Global('t', d.container());
        }
        k if k.is_type() => 't',
        Kind::Namespace => 'n',
        Kind::Macro => 'm',
        _ => 'v',
    };
    Key::Global(group, d.full_name())
}

/// What the cursor is on.
pub enum Target {
    Syms(Tok, Vec<D>),
    Include(usize),
    Number(Tok),
    None,
}

impl LanguageServer for Server {
    fn update(&mut self, update: Update, text: &str) {
        let uri = update.uri.clone();
        if let Some(project) = &update.project {
            self.ix.place(&uri, project, &update.includes);
        }
        match update.version {
            // Live edits are parsed lazily before the next request.
            Some(version) => {
                let base = match update.range {
                    Some(_) => self
                        .pending
                        .remove(&uri)
                        .map(|p| p.1)
                        .or_else(|| {
                            self.ix
                                .id(&uri)
                                .and_then(|id| self.ix.slot(id))
                                .map(|s| s.doc.text.clone())
                        })
                        .unwrap_or_default(),
                    None => String::new(),
                };
                let mut source = base;
                match update.range {
                    Some([a, b])
                        if a <= b
                            && b <= source.len()
                            && source.is_char_boundary(a)
                            && source.is_char_boundary(b) =>
                    {
                        source.replace_range(a..b, text)
                    }
                    _ => source = text.to_string(),
                }
                self.pending.insert(uri, (version, source));
            }
            None if update.config => self.ix.update_config(&uri, text),
            None => {
                self.pending.remove(&uri);
                self.ix.update(&uri, None, update.range, text);
            }
        }
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        crate::start_metering();
        match method {
            "initialize" => {
                self.on_demand = params["vtcode"]["onDemand"] == true;
                return capabilities();
            }
            "vtcode/project" => {
                if let Some(uri) = params["uri"].as_str() {
                    self.ix.set_project(uri, strings(&params["settings"]));
                }
                return Value::Null;
            }
            "vtcode/links" => {
                if let (Some(uri), Some(project)) =
                    (params["uri"].as_str(), params["project"].as_str())
                {
                    let includes: Vec<(String, String)> =
                        serde_json::from_value(params["includes"].clone()).unwrap_or_default();
                    self.ix.place(uri, project, &includes);
                }
                return Value::Null;
            }
            "vtcode/searched" => {
                self.note_search(params);
                return Value::Null;
            }
            "textDocument/didClose" => {
                if let Some(uri) = params["textDocument"]["uri"].as_str() {
                    self.pending.remove(uri);
                    self.ix.close(uri);
                }
                return Value::Null;
            }
            "initialized"
            | "textDocument/didSave"
            | "$/setTrace"
            | "workspace/didChangeConfiguration" => return Value::Null,
            _ => {}
        }
        self.flush();
        self.ix.budget.set(0);
        let uri = params["textDocument"]["uri"].as_str();
        self.ix
            .look_from(uri.or_else(|| params["item"]["uri"].as_str()));
        if self.on_demand
            && params["vtcodeFinal"] != true
            && let Some((look, words)) = crate::needs::needs(self, method, params)
        {
            return needs(look, &words);
        }
        let result = crate::features::dispatch(&*self, method, params);
        fit_response(result.unwrap_or(Value::Null))
    }
}

/// The host refuses responses over 2 MiB. Trim the largest list (references
/// to a common macro, tokens of a huge file) until the response fits.
pub const MAX_RESPONSE: usize = 1900 << 10;

pub fn fit_response(mut v: Value) -> Value {
    for _ in 0..8 {
        let Ok(len) = serde_json::to_vec(&v).map(|b| b.len()) else {
            return Value::Null;
        };
        if len <= MAX_RESPONSE {
            return v;
        }
        let ratio = MAX_RESPONSE as f64 / len as f64 * 0.95;
        let Some(list) = largest_list(&mut v) else {
            return Value::Null;
        };
        // Semantic tokens come in groups of five.
        let unit = if list.len() % 5 == 0 && list.iter().take(5).all(Value::is_u64) {
            5
        } else {
            1
        };
        let keep = ((list.len() as f64 * ratio) as usize) / unit * unit;
        list.truncate(keep);
    }
    Value::Null
}

fn largest_list(v: &mut Value) -> Option<&mut Vec<Value>> {
    fn size(v: &Value) -> usize {
        match v {
            Value::Array(a) => a.len(),
            Value::Object(o) => o.values().map(size).max().unwrap_or(0),
            _ => 0,
        }
    }
    enum Step {
        Index(usize),
        Key(String),
    }
    // Find the path to the longest list immutably, then walk it.
    let mut path = Vec::new();
    let mut at: &Value = v;
    loop {
        match at {
            Value::Array(a) => {
                let Some(i) = (0..a.len()).max_by_key(|&i| size(&a[i])) else {
                    break;
                };
                if size(&a[i]) <= a.len() {
                    break;
                }
                path.push(Step::Index(i));
                at = &a[i];
            }
            Value::Object(o) => {
                let (k, x) = o.iter().max_by_key(|(_, x)| size(x))?;
                path.push(Step::Key(k.clone()));
                at = x;
            }
            _ => return None,
        }
    }
    let mut cur = v;
    for step in path {
        cur = match step {
            Step::Index(i) => cur.get_mut(i)?,
            Step::Key(k) => cur.get_mut(k.as_str())?,
        };
    }
    cur.as_array_mut()
}

/// The derived-class map and how far its build got.
pub struct Derived {
    rev: u64,
    map: Rc<HashMap<String, Vec<Entry>>>,
    /// The first workspace file not yet scanned.
    next: u32,
    done: bool,
}

pub fn capabilities() -> Value {
    json!({"capabilities":{
        "textDocumentSync": 2,
        "hoverProvider": true,
        "definitionProvider": true,
        "declarationProvider": true,
        "typeDefinitionProvider": true,
        "implementationProvider": true,
        "referencesProvider": true,
        "documentHighlightProvider": true,
        "documentSymbolProvider": true,
        "workspaceSymbolProvider": true,
        "renameProvider": {"prepareProvider": true},
        "foldingRangeProvider": true,
        "selectionRangeProvider": true,
        "documentLinkProvider": {},
        "callHierarchyProvider": true,
        "typeHierarchyProvider": true,
        "inlayHintProvider": true,
        "codeActionProvider": {"codeActionKinds": ["quickfix", "refactor"]},
        "signatureHelpProvider": {"triggerCharacters": ["(", ",", "<"], "retriggerCharacters": [")"]},
        "completionProvider": {"triggerCharacters": [".", ">", ":", "<", "\"", "/", "#"], "resolveProvider": false},
        "diagnosticProvider": {"interFileDependencies": true, "workspaceDiagnostics": false},
        "semanticTokensProvider": {
            "legend": {"tokenTypes": crate::semantic::TYPES, "tokenModifiers": crate::semantic::MODIFIERS},
            "full": true
        }
    }})
}

fn strings(v: &Value) -> Vec<String> {
    let list = v.as_array().into_iter().flatten();
    list.filter_map(|x| x.as_str().map(str::to_string))
        .collect()
}

impl Server {
    /// The host finished a search, or its results no longer hold.
    fn note_search(&mut self, params: &Value) {
        if params["reset"] == true {
            self.searched.clear();
            return;
        }
        let Ok(look) = serde_json::from_value::<Look>(params["look"].clone()) else {
            return;
        };
        if look == Look::Headers {
            self.ix.headers = strings(&params["paths"])
                .iter()
                .map(|uri| crate::index::path_key(uri))
                .collect();
        }
        for word in strings(&params["words"]) {
            self.searched
                .insert((look, word), params["limited"] == true);
        }
    }

    pub fn flush(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        for (uri, (version, text)) in std::mem::take(&mut self.pending) {
            self.ix.update(&uri, Some(version), None, &text);
        }
    }

    pub fn r(&self) -> R<'_> {
        R::new(&self.ix)
    }

    /// Document id, parse and byte offset of a request position.
    pub fn at(&self, params: &Value) -> Option<(u32, Rc<Doc>, u32)> {
        let uri = params["textDocument"]["uri"].as_str()?;
        let id = self.ix.id(uri)?;
        let doc = self.ix.full(id)?;
        let (line, ch) = pos(params)?;
        let off = doc.lines.offset(&doc.text, line, ch);
        Some((id, doc, off))
    }

    pub fn doc(&self, params: &Value) -> Option<(u32, Rc<Doc>)> {
        let uri = params["textDocument"]["uri"].as_str()?;
        let id = self.ix.id(uri)?;
        Some((id, self.ix.full(id)?))
    }

    pub fn uri(&self, id: u32) -> &str {
        self.ix.slot(id).map_or("", |s| s.uri.as_str())
    }

    pub fn location(&self, id: u32, start: u32, end: u32) -> Option<Value> {
        let slot = self.ix.slot(id)?;
        if slot.builtin.is_some() {
            return None;
        }
        let doc = &slot.doc;
        Some(json!({"uri": slot.uri, "range": doc.lines.range(&doc.text, start, end)}))
    }

    pub fn location_of(&self, d: &D) -> Option<Value> {
        let decl = d.decl();
        self.location(d.id, decl.name.0, decl.name.1)
    }

    /// Identifier, number or include under the cursor.
    pub fn target(&self, id: u32, doc: &Rc<Doc>, off: u32) -> Target {
        // Includes.
        for (i, inc) in doc.pre.includes.iter().enumerate() {
            let line_start = doc.lines.start(doc.lines.line_of(inc.span.0));
            let line_end = doc.text[inc.span.1 as usize..]
                .find('\n')
                .map_or(doc.text.len() as u32, |n| inc.span.1 + n as u32);
            if line_start <= off && off <= line_end {
                return Target::Include(i);
            }
        }
        let Some((tok, in_pp)) = ident_at(doc, off) else {
            return Target::None;
        };
        if tok.kind == K::Number {
            return Target::Number(tok);
        }
        if tok.kind != K::Ident {
            return Target::None;
        }
        let r = self.r();
        let syms = if in_pp {
            self.resolve_pp(&r, id, doc, tok)
        } else {
            self.resolve(&r, id, doc, tok)
        };
        Target::Syms(tok, syms)
    }

    /// Resolve an identifier token in a directive: macro names and
    /// `defined(X)`.
    fn resolve_pp(&self, r: &R, id: u32, doc: &Rc<Doc>, tok: Tok) -> Vec<D> {
        let name = tok.text(&doc.text);
        // The defining directive itself.
        if let Some(i) = doc.decl_index_at(tok.start) {
            return vec![D {
                doc: doc.clone(),
                id,
                idx: i,
            }];
        }
        let mut v: Vec<D> = self.macros(r, id, name);
        if v.is_empty() {
            let loc = Loc {
                id,
                doc: doc.clone(),
                off: tok.start,
            };
            v = r.lookup(name, &loc);
        }
        v
    }

    /// Macro definitions of `name`, those in the include closure first.
    pub fn macros(&self, r: &R, id: u32, name: &str) -> Vec<D> {
        let v: Vec<D> = self
            .ix
            .entries(name)
            .filter_map(|&e| r.d(e))
            .filter(|d| d.kind() == Kind::Macro)
            .collect();
        if v.is_empty() {
            return v;
        }
        let closure = self.ix.closure(id);
        let (mut inside, outside): (Vec<D>, Vec<D>) =
            v.into_iter().partition(|d| closure.contains(&d.id));
        if inside.is_empty() {
            inside = outside;
        }
        inside
    }

    /// Resolve a structural identifier token.
    pub fn resolve(&self, r: &R, id: u32, doc: &Rc<Doc>, tok: Tok) -> Vec<D> {
        // Loops over a whole file or function resolve token after token:
        // past the budget they get nothing and finish with what they have.
        if crate::low_fuel() {
            return Vec::new();
        }
        let name = tok.text(&doc.text);
        // A declaration's own name.
        if let Some(i) = doc.decl_index_at(tok.start) {
            let d = D {
                doc: doc.clone(),
                id,
                idx: i,
            };
            if d.kind() == Kind::Using {
                let target = r.qualified(&d.decl().ty, &d.loc());
                if !target.is_empty() {
                    return target;
                }
            }
            return vec![d];
        }
        // Macros shadow everything once they are included.
        let macros = self.macros(r, id, name);
        if !macros.is_empty() {
            let closure = self.ix.closure(id);
            if macros.iter().any(|d| closure.contains(&d.id)) {
                return macros;
            }
        }
        let Some(ti) = doc.tok_index(tok.start) else {
            return Vec::new();
        };
        let loc = Loc {
            id,
            doc: doc.clone(),
            off: tok.start,
        };
        let prev = if ti > 0 {
            doc.toks[ti - 1].text(&doc.text)
        } else {
            ""
        };
        match prev {
            "." | "->" => {
                let start = expr_start(doc, ti - 1);
                let a = doc.toks[start].start as usize;
                let b = doc.toks[ti - 1].start as usize;
                let text = &doc.text[a..b];
                let oloc = Loc {
                    off: a as u32,
                    ..loc.clone()
                };
                let Some(mut t) = r.eval(text, &oloc) else {
                    return Vec::new();
                };
                if prev == "->" {
                    t = if t.ptr > 0 {
                        t.deref().unwrap()
                    } else {
                        match r.call_member(&t.value_type(), "operator->", 0) {
                            Some(p) => p.deref().unwrap_or(p),
                            None => return Vec::new(),
                        }
                    };
                }
                let (ms, _) = r.members_named(&t.value_type(), name);
                ms
            }
            "::" => {
                let start = qual_start(doc, ti);
                let a = doc.toks[start].start as usize;
                let path = crate::lex::spell(&doc.text, &doc.toks[start..=ti]);
                let path: String = strip_template_args(&path);
                let mut v = r.qualified(
                    &path,
                    &Loc {
                        off: a as u32,
                        ..loc.clone()
                    },
                );
                if v.is_empty() {
                    // `Type::member` where Type is a typedef or template.
                    let qual_text = path.rsplit_once("::").map(|p| p.0).unwrap_or("");
                    if let Some(V::Type(t)) = r.eval_value(qual_text, &loc) {
                        v = r.members_named(&t, name).0;
                    }
                }
                v
            }
            _ => {
                // Out-of-line definitions name their class: `Foo::bar` is
                // handled above. Constructor initializers name members.
                let mut v = r.lookup(name, &loc);
                if v.is_empty()
                    && self.in_ctor_init(doc, ti)
                    && let Some(c) = r.enclosing_class(&loc)
                {
                    v = r.member_lookup(&c, name);
                }
                if v.is_empty() {
                    v = macros;
                }
                v
            }
        }
    }

    fn in_ctor_init(&self, doc: &Doc, ti: usize) -> bool {
        let next = doc.toks.get(ti + 1).map_or("", |t| t.text(&doc.text));
        let prev = if ti > 0 {
            doc.toks[ti - 1].text(&doc.text)
        } else {
            ""
        };
        matches!(next, "(" | "{") && matches!(prev, ":" | ",")
    }

    /// The same symbol's other declarations: declaration and definition of
    /// a function or class across files.
    pub fn group(&self, r: &R, d: &D) -> Vec<D> {
        let key = key_of(d);
        let Key::Global(_, full) = &key else {
            return vec![d.clone()];
        };
        let name = d.name().to_string();
        let mut out: Vec<D> = Vec::new();
        for &e in self.ix.entries(&name) {
            let Some(o) = r.d(e) else { continue };
            if key_of(&o) == key {
                out.push(o);
            }
        }
        if out.is_empty() {
            out.push(d.clone());
        }
        let _ = full;
        out
    }

    /// Derived classes by base class full name.
    /// Records by the base classes they name. Large workspaces take more than
    /// one request's budget: the map is built in slices, resuming at the
    /// next file, and each request uses what is there so far.
    pub fn derived(&self) -> Rc<HashMap<String, Vec<Entry>>> {
        let mut cell = self.derived.borrow_mut();
        let state = match &mut *cell {
            Some(d) if d.rev == self.ix.rev => d,
            _ => cell.insert(Derived {
                rev: self.ix.rev,
                map: Rc::default(),
                next: 0,
                done: false,
            }),
        };
        if state.done {
            return state.map.clone();
        }
        let map = Rc::make_mut(&mut state.map);
        let mut finished = true;
        for (id, slot) in self.ix.workspace_docs() {
            if id < state.next {
                continue;
            }
            if crate::low_fuel() {
                state.next = id;
                finished = false;
                break;
            }
            // Each file gets the resolver's full step budget.
            let r = self.r();
            for (i, d) in slot.doc.decls.iter().enumerate() {
                if !d.kind.is_record() || d.ty.is_empty() || d.has(flag::FORWARD) {
                    continue;
                }
                let dd = D {
                    doc: slot.doc.clone(),
                    id,
                    idx: i as u32,
                };
                for b in r.bases_of(&dd, &Default::default()) {
                    map.entry(b.name.trim_start_matches("::").to_string())
                        .or_default()
                        .push(dd.entry());
                }
            }
        }
        state.done = finished;
        state.map.clone()
    }

    pub fn closure_ids(&self, id: u32) -> Rc<HashSet<u32>> {
        self.ix.closure(id)
    }
}

/// Identifier or number token at an offset, also inside directives.
pub fn ident_at(doc: &Doc, off: u32) -> Option<(Tok, bool)> {
    if let Some(i) = doc.token_at(off) {
        let t = doc.toks[i];
        if matches!(t.kind, K::Ident | K::Number) {
            return Some((t, false));
        }
    }
    let i = doc.pp.partition_point(|t| t.end < off);
    let mut best = None;
    for t in doc
        .pp
        .get(i..(i + 2).min(doc.pp.len()))
        .into_iter()
        .flatten()
    {
        if t.start <= off && off <= t.end && matches!(t.kind, K::Ident | K::Number) {
            best = Some((*t, true));
            break;
        }
    }
    best
}

/// Start token of the postfix expression ending before token `end`.
pub fn expr_start(doc: &Doc, end: usize) -> usize {
    let s = |i: usize| doc.toks[i].text(&doc.text);
    let mut i = end;
    loop {
        if i == 0 {
            return 0;
        }
        let j = i - 1;
        let t = doc.toks[j];
        match t.text(&doc.text) {
            ")" | "]" => {
                let open = doc.pair[j];
                if open == u32::MAX {
                    return i;
                }
                i = open as usize;
                // A parenthesized primary or a call; both continue.
                if i > 0 && matches!(s(i - 1), "." | "->" | "::") {
                    continue;
                }
                if i > 0
                    && (doc.toks[i - 1].kind == K::Ident || matches!(s(i - 1), ")" | "]" | ">"))
                {
                    continue;
                }
                return i;
            }
            ">" => {
                // Template arguments of a call or name.
                let mut depth = 0;
                let mut k = j;
                loop {
                    match s(k) {
                        ">" => depth += 1,
                        "<" => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        ";" | "{" | "}" => return i,
                        _ => {}
                    }
                    if k == 0 {
                        return i;
                    }
                    k -= 1;
                }
                if k > 0 && doc.toks[k - 1].kind == K::Ident {
                    i = k;
                    continue;
                }
                return i;
            }
            "this" => return j,
            "::" => i = j,
            _ if t.kind == K::Ident => {
                i = j;
                if i > 0 && matches!(s(i - 1), "." | "->" | "::") {
                    i -= 1;
                    // Continue before the operator.
                    continue;
                }
                return i;
            }
            _ if matches!(t.kind, K::Str | K::Number | K::Char) => return j,
            _ => return i,
        }
    }
}

/// Start of a qualified name ending at token `last` (an identifier after `::`).
pub fn qual_start(doc: &Doc, last: usize) -> usize {
    let s = |i: usize| doc.toks[i].text(&doc.text);
    let mut i = last;
    while i >= 2 && s(i - 1) == "::" {
        let mut j = i - 2;
        if s(j) == ">" {
            // Skip template arguments.
            let mut depth = 0;
            loop {
                match s(j) {
                    ">" => depth += 1,
                    "<" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                if j == 0 {
                    return i;
                }
                j -= 1;
            }
            if j == 0 {
                return i;
            }
            j -= 1;
        }
        if doc.toks[j].kind != K::Ident {
            break;
        }
        i = j;
    }
    if i >= 1 && s(i - 1) == "::" {
        i -= 1;
    }
    i
}

pub fn strip_template_args(path: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in path.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 && !c.is_whitespace() => out.push(c),
            _ => {}
        }
    }
    out
}
