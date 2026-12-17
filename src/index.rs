//! The workspace index: documents, a global name table of every non-local
//! declaration, include resolution and caches. Declarations are identified by
//! `(document, name offset)` so outline and full parses of the same text agree.
use crate::config::{Config, normalize};
use crate::parse::{Decl, Doc, Kind, flag, is_cpp_path};
use crate::pp::Env;
use percent_encoding::percent_decode_str;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct Entry {
    pub doc: u32,
    pub off: u32,
}

pub struct Slot {
    pub uri: String,
    pub key: String,
    pub doc: Rc<Doc>,
    pub open: bool,
    /// Header name for bundled standard library declarations.
    pub builtin: Option<&'static str>,
    /// Container for each declaration index; None for locals.
    pub conts: Vec<Option<Box<str>>>,
    pub rev: u64,
}

impl Slot {
    pub fn dir(&self) -> &str {
        self.key.rsplit_once('/').map_or("", |(d, _)| d)
    }
    pub fn file_name(&self) -> &str {
        self.key.rsplit('/').next().unwrap_or(&self.key)
    }
    pub fn display_name(&self) -> String {
        if let Some(h) = self.builtin {
            return format!("<{h}>");
        }
        let name = self.uri.rsplit('/').next().unwrap_or(&self.uri);
        percent_decode_str(name).decode_utf8_lossy().into_owned()
    }
}

/// Normalized path key of a file URI: decoded, `/` separated and lower case
/// for Windows drive paths.
pub fn path_key(uri: &str) -> String {
    let rest = uri
        .strip_prefix("file://")
        .unwrap_or(uri.split_once("://").map_or(uri, |(_, r)| r));
    let decoded = percent_decode_str(rest).decode_utf8_lossy();
    let mut p = decoded.replace('\\', "/");
    // `/c:/x` → `c:/x`
    if p.len() > 2 && p.as_bytes()[0] == b'/' && p.as_bytes()[2] == b':' {
        p.remove(0);
    }
    normalize(&p)
}

pub struct Index {
    pub slots: Vec<Option<Slot>>,
    pub by_uri: HashMap<String, u32>,
    pub by_key: HashMap<String, u32>,
    pub by_file: HashMap<String, Vec<u32>>,
    pub builtin: HashMap<&'static str, u32>,
    pub names: HashMap<Box<str>, Vec<Entry>>,
    /// Non-local declarations by container.
    pub members: HashMap<Box<str>, Vec<Entry>>,
    /// Bumped when the set of documents changes.
    pub files_rev: u64,
    /// Bumped on every change.
    pub rev: u64,
    pub config: Config,
    pub env: Env,
    pub include_dirs: Vec<String>,
    pub cpp_sources: usize,
    pub c_sources: usize,
    inc_cache: RefCell<HashMap<u32, (u64, Rc<Vec<Option<u32>>>)>>,
    closure_cache: RefCell<Vec<(u32, u64, Rc<HashSet<u32>>)>>,
    full_cache: RefCell<Vec<(u32, u64, Rc<Doc>)>>,
    includers_cache: RefCell<Option<(u64, Rc<HashMap<u32, Vec<u32>>>)>>,
    /// Macros whose bodies close or open braces, by defining document.
    brace: HashMap<Box<str>, Vec<(u32, (u8, u8))>>,
    /// Bytes parsed on demand in the current request.
    pub budget: std::cell::Cell<usize>,
}

pub const NO_DOC: u32 = u32::MAX;

impl Default for Index {
    fn default() -> Self {
        let mut ix = Index {
            slots: Vec::new(),
            by_uri: HashMap::new(),
            by_key: HashMap::new(),
            by_file: HashMap::new(),
            builtin: HashMap::new(),
            names: HashMap::new(),
            members: HashMap::new(),
            files_rev: 0,
            rev: 0,
            config: Config::default(),
            env: Env::default(),
            include_dirs: Vec::new(),
            cpp_sources: 0,
            c_sources: 0,
            inc_cache: Default::default(),
            closure_cache: Default::default(),
            full_cache: Default::default(),
            includers_cache: Default::default(),
            brace: HashMap::new(),
            budget: Default::default(),
        };
        ix.load_builtins();
        ix
    }
}

fn cpp_markers(text: &str) -> bool {
    text.contains("::")
        || text.contains("namespace ")
        || text.contains("template")
        || text.contains("class ")
        || text.contains("public:")
}

impl Index {
    fn load_builtins(&mut self) {
        for (name, text) in crate::stdlib::headers() {
            let uri = format!("vtcode-std:///{name}");
            let doc = Doc::parse(text, true, &Env::default(), false);
            let id = self.insert_slot(uri, Rc::new(doc), false, Some(name));
            self.builtin.insert(name, id);
        }
        for &(alias, target) in crate::stdlib::ALIASES {
            if let Some(&id) = self.builtin.get(target) {
                self.builtin.insert(alias, id);
            }
        }
    }

    pub fn slot(&self, id: u32) -> Option<&Slot> {
        self.slots.get(id as usize)?.as_ref()
    }

    pub fn id(&self, uri: &str) -> Option<u32> {
        self.by_uri.get(uri).copied()
    }

    pub fn decl(&self, e: Entry) -> Option<(&Slot, &Decl)> {
        let s = self.slot(e.doc)?;
        Some((s, s.doc.decl_at(e.off)?))
    }

    /// Container string of a non-local declaration.
    pub fn container(&self, e: Entry) -> Option<&str> {
        let s = self.slot(e.doc)?;
        let i = s.doc.decl_index_at(e.off)?;
        s.conts.get(i as usize)?.as_deref()
    }

    pub fn dialect_cpp(&self, uri: &str, text: &str) -> bool {
        match is_cpp_path(uri) {
            Some(c) => c,
            None => cpp_markers(text) || self.cpp_sources > 0 || self.c_sources == 0,
        }
    }

    fn env_for(&self) -> Env {
        let mut env = self.env.clone();
        env.brace_macros.clear();
        env
    }

    fn insert_slot(
        &mut self,
        uri: String,
        doc: Rc<Doc>,
        open: bool,
        builtin: Option<&'static str>,
    ) -> u32 {
        let key = if builtin.is_some() {
            uri.clone()
        } else {
            path_key(&uri)
        };
        let id = self.slots.len() as u32;
        self.files_rev += 1;
        self.rev += 1;
        if builtin.is_none() {
            let file = key.rsplit('/').next().unwrap_or(&key).to_string();
            self.by_file.entry(file).or_default().push(id);
            self.by_key.insert(key.clone(), id);
            match is_cpp_path(&uri) {
                Some(true)
                    if !matches!(
                        uri.rsplit('.').next(),
                        Some("hpp" | "hh" | "hxx" | "h++" | "inl" | "ipp" | "tpp" | "tcc")
                    ) =>
                {
                    self.cpp_sources += 1
                }
                Some(false) => self.c_sources += 1,
                _ => {}
            }
        }
        self.by_uri.insert(uri.clone(), id);
        let mut slot = Slot {
            uri,
            key,
            doc,
            open,
            builtin,
            conts: Vec::new(),
            rev: self.rev,
        };
        Self::fill_conts(&mut slot);
        self.register(id, &slot);
        self.slots.push(Some(slot));
        id
    }

    fn fill_conts(slot: &mut Slot) {
        let doc = &slot.doc;
        slot.conts = doc
            .decls
            .iter()
            .map(|d| {
                if d.kind == Kind::Macro {
                    Some("".into())
                } else if doc.is_local(d) || d.kind == Kind::TemplateParam {
                    None
                } else {
                    Some(doc.decl_container(d).into())
                }
            })
            .collect();
    }

    fn register(&mut self, id: u32, slot: &Slot) {
        if slot.builtin.is_none() {
            for (name, effect) in brace_macros(&slot.doc) {
                self.brace
                    .entry(name.into())
                    .or_default()
                    .push((id, effect));
            }
        }
        for (i, d) in slot.doc.decls.iter().enumerate() {
            if slot.conts[i].is_none() || d.has(flag::ANON) || d.has(flag::FRIEND) {
                continue;
            }
            let name = slot.doc.name(d);
            let e = Entry {
                doc: id,
                off: d.name.0,
            };
            self.names.entry(name.into()).or_default().push(e);
            if let Some(c) = &slot.conts[i] {
                self.members.entry(c.clone()).or_default().push(e);
            }
        }
    }

    fn unregister(&mut self, id: u32) {
        let Some(slot) = self.slot(id) else { return };
        let macros: Vec<Box<str>> = brace_macros(&slot.doc)
            .into_iter()
            .map(|(n, _)| n.into())
            .collect();
        for n in macros {
            if let Some(v) = self.brace.get_mut(&n) {
                v.retain(|e| e.0 != id);
                if v.is_empty() {
                    self.brace.remove(&n);
                }
            }
        }
        let Some(slot) = self.slot(id) else { return };
        let names: Vec<Box<str>> = slot
            .doc
            .decls
            .iter()
            .enumerate()
            .filter(|(i, _)| slot.conts[*i].is_some())
            .map(|(_, d)| slot.doc.name(d).into())
            .collect();
        let mut conts: Vec<Box<str>> = slot.conts.iter().flatten().cloned().collect();
        conts.sort();
        conts.dedup();
        for c in conts {
            if let Some(v) = self.members.get_mut(&c) {
                v.retain(|e| e.doc != id);
                if v.is_empty() {
                    self.members.remove(&c);
                }
            }
        }
        for n in names {
            if let Some(v) = self.names.get_mut(&n) {
                v.retain(|e| e.doc != id);
                if v.is_empty() {
                    self.names.remove(&n);
                }
            }
        }
    }

    /// A settings file the host supplies from the manifest's `configFiles`.
    pub fn update_config(&mut self, uri: &str, text: &str) {
        self.config.update(uri, text);
        self.apply_config();
    }

    pub fn update(
        &mut self,
        uri: &str,
        version: Option<i32>,
        range: Option<[usize; 2]>,
        text: &str,
    ) {
        if Config::is_config(uri) {
            if range.is_none() {
                self.update_config(uri, text);
            }
            return;
        }
        let existing = self.id(uri);
        let mut source = match (existing, range) {
            (Some(id), Some([a, b])) => {
                let mut s = self
                    .slot(id)
                    .map(|s| s.doc.text.clone())
                    .unwrap_or_default();
                if a <= b && b <= s.len() && s.is_char_boundary(a) && s.is_char_boundary(b) {
                    s.replace_range(a..b, text);
                } else {
                    s = text.to_string();
                }
                s
            }
            _ => text.to_string(),
        };
        if source.len() > crate::MAX_DOC {
            source.clear();
        }
        let open = version.is_some()
            || existing
                .and_then(|id| self.slot(id))
                .is_some_and(|s| s.open && range.is_some());
        let cpp = self.dialect_cpp(uri, &source);
        let mut env = self.env_for();
        env.brace_macros = self.brace_macros_for(&source);
        let doc = Rc::new(Doc::parse(source, cpp, &env, open));
        let doc = if open { doc } else { Rc::new(strip(doc)) };
        self.rev += 1;
        match existing {
            Some(id) => {
                self.unregister(id);
                let rev = self.rev;
                let mut slot = self.slots[id as usize].take().unwrap();
                slot.doc = doc;
                slot.open = open;
                slot.rev = rev;
                Self::fill_conts(&mut slot);
                self.register(id, &slot);
                self.slots[id as usize] = Some(slot);
            }
            None => {
                self.insert_slot(uri.to_string(), doc, open, None);
            }
        }
    }

    pub fn close(&mut self, uri: &str) {
        if Config::is_config(uri) || self.config.files.contains_key(uri) {
            self.config.remove(uri);
            self.apply_config();
            return;
        }
        let Some(id) = self.id(uri) else { return };
        self.unregister(id);
        self.by_uri.remove(uri);
        if let Some(slot) = self.slots[id as usize].take() {
            self.by_key.remove(&slot.key);
            if let Some(v) = self.by_file.get_mut(slot.file_name()) {
                v.retain(|&d| d != id);
            }
            match is_cpp_path(uri) {
                Some(true)
                    if self.cpp_sources > 0
                        && !matches!(
                            uri.rsplit('.').next(),
                            Some("hpp" | "hh" | "hxx" | "h++" | "inl" | "ipp" | "tpp" | "tcc")
                        ) =>
                {
                    self.cpp_sources -= 1
                }
                Some(false) if self.c_sources > 0 => self.c_sources -= 1,
                _ => {}
            }
        }
        self.files_rev += 1;
        self.rev += 1;
        self.full_cache.borrow_mut().retain(|e| e.0 != id);
    }

    fn apply_config(&mut self) {
        self.include_dirs = self.config.include_dirs();
        self.env.defines = self.config.defines();
        self.files_rev += 1;
        self.rev += 1;
        // Open documents are re-evaluated with the new defines.
        let open: Vec<(String, String)> = self
            .slots
            .iter()
            .flatten()
            .filter(|s| s.open)
            .map(|s| (s.uri.clone(), s.doc.text.clone()))
            .collect();
        for (uri, text) in open {
            self.update(&uri, Some(0), None, &text);
        }
    }

    /// Workspace macros whose bodies close or open braces, used by name in
    /// this text.
    fn brace_macros_for(&self, text: &str) -> HashMap<String, (u8, u8)> {
        self.brace
            .iter()
            .filter(|(name, _)| text.contains(&***name))
            .filter_map(|(name, v)| Some((name.to_string(), v.first()?.1)))
            .collect()
    }

    /// A parse with function bodies, for documents indexed as outlines.
    pub fn full(&self, id: u32) -> Option<Rc<Doc>> {
        let slot = self.slot(id)?;
        if slot.doc.full {
            return Some(slot.doc.clone());
        }
        let mut cache = self.full_cache.borrow_mut();
        if let Some(pos) = cache.iter().position(|e| e.0 == id && e.1 == slot.rev) {
            let e = cache.remove(pos);
            let doc = e.2.clone();
            cache.push(e);
            return Some(doc);
        }
        self.budget.set(self.budget.get() + slot.doc.text.len());
        let mut env = self.env_for();
        env.brace_macros = self.brace_macros_for(&slot.doc.text);
        let doc = Rc::new(Doc::parse(slot.doc.text.clone(), slot.doc.cpp, &env, true));
        cache.retain(|e| e.0 != id);
        cache.push((id, slot.rev, doc.clone()));
        if cache.len() > 12 {
            cache.remove(0);
        }
        Some(doc)
    }

    pub fn open_docs(&self) -> impl Iterator<Item = (u32, &Slot)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().filter(|s| s.open).map(|s| (i as u32, s)))
    }

    pub fn workspace_docs(&self) -> impl Iterator<Item = (u32, &Slot)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| {
            s.as_ref()
                .filter(|s| s.builtin.is_none())
                .map(|s| (i as u32, s))
        })
    }

    // ── Includes ───────────────────────────────────────────────────────

    pub fn resolve_include(&self, from: u32, path: &str, angled: bool) -> Option<u32> {
        let slot = self.slot(from)?;
        let rel = normalize_rel(path)?;
        if slot.builtin.is_some() {
            return self.builtin.get(rel.as_str()).copied();
        }
        let dir = slot.dir();
        if !angled && let Some(&id) = self.by_key.get(&normalize(&format!("{dir}/{rel}"))) {
            return Some(id);
        }
        for inc in &self.include_dirs {
            if let Some(&id) = self.by_key.get(&normalize(&format!("{inc}/{rel}"))) {
                return Some(id);
            }
        }
        // Conventional layouts: `include/` next to the source folder.
        let mut d = dir;
        for _ in 0..6 {
            let Some((parent, _)) = d.rsplit_once('/') else {
                break;
            };
            for sub in ["include", "inc", "src"] {
                if let Some(&id) = self
                    .by_key
                    .get(&normalize(&format!("{parent}/{sub}/{rel}")))
                {
                    return Some(id);
                }
            }
            if let Some(&id) = self.by_key.get(&normalize(&format!("{parent}/{rel}"))) {
                return Some(id);
            }
            d = parent;
        }
        if angled && let Some(&id) = self.builtin.get(rel.as_str()) {
            return Some(id);
        }
        // Any indexed file whose path ends with the include path, closest first.
        let file = rel.rsplit('/').next().unwrap_or(&rel).to_ascii_lowercase();
        let suffix = format!("/{}", rel.to_ascii_lowercase());
        let candidates = self
            .by_file
            .get(&file)
            .or_else(|| self.by_file.get(rel.rsplit('/').next().unwrap_or(&rel)))?;
        candidates
            .iter()
            .filter_map(|&id| {
                let s = self.slot(id)?;
                (s.key.to_ascii_lowercase().ends_with(&suffix) || s.key.eq_ignore_ascii_case(&rel))
                    .then(|| (affinity(&s.key, &slot.key), id))
            })
            .max()
            .map(|(_, id)| id)
            .or_else(|| self.builtin.get(rel.as_str()).copied())
    }

    /// Resolved targets of a document's includes, in directive order.
    pub fn includes(&self, id: u32) -> Rc<Vec<Option<u32>>> {
        if let Some((rev, v)) = self.inc_cache.borrow().get(&id)
            && *rev == self.files_rev
        {
            return v.clone();
        }
        let v: Rc<Vec<Option<u32>>> = Rc::new(
            self.slot(id)
                .map(|s| {
                    s.doc
                        .pre
                        .includes
                        .iter()
                        .map(|inc| self.resolve_include(id, &inc.path, inc.angled))
                        .collect()
                })
                .unwrap_or_default(),
        );
        self.inc_cache
            .borrow_mut()
            .insert(id, (self.files_rev, v.clone()));
        v
    }

    /// Documents reachable through includes, including `id` itself and,
    /// for a source file, its header's includes.
    pub fn closure(&self, id: u32) -> Rc<HashSet<u32>> {
        let rev = self.files_rev;
        if let Some(e) = self
            .closure_cache
            .borrow()
            .iter()
            .find(|e| e.0 == id && e.1 == rev)
        {
            return e.2.clone();
        }
        let mut seen = HashSet::new();
        let mut stack = vec![id];
        if let Some(h) = self.counterpart(id) {
            stack.push(h);
        }
        while let Some(d) = stack.pop() {
            if !seen.insert(d) || seen.len() > 4000 {
                continue;
            }
            for t in self.includes(d).iter().flatten() {
                if !seen.contains(t) {
                    stack.push(*t);
                }
            }
        }
        let set = Rc::new(seen);
        let mut c = self.closure_cache.borrow_mut();
        c.retain(|e| e.1 == rev);
        c.push((id, rev, set.clone()));
        if c.len() > 16 {
            c.remove(0);
        }
        set
    }

    /// Reverse include edges for the current document set.
    pub fn includers(&self) -> Rc<HashMap<u32, Vec<u32>>> {
        if let Some((rev, m)) = &*self.includers_cache.borrow()
            && *rev == self.files_rev
        {
            return m.clone();
        }
        let mut map: HashMap<u32, Vec<u32>> = HashMap::new();
        for (id, _) in self.workspace_docs() {
            for t in self.includes(id).iter().flatten() {
                map.entry(*t).or_default().push(id);
            }
        }
        let m = Rc::new(map);
        *self.includers_cache.borrow_mut() = Some((self.files_rev, m.clone()));
        m
    }

    /// Header for a source file or source for a header, by file stem.
    pub fn counterpart(&self, id: u32) -> Option<u32> {
        let slot = self.slot(id)?;
        if slot.builtin.is_some() {
            return None;
        }
        let name = slot.file_name();
        let (stem, ext) = name.rsplit_once('.')?;
        let header = matches!(ext, "h" | "hpp" | "hh" | "hxx" | "h++" | "inl");
        let wanted: &[&str] = if header {
            &["cpp", "cc", "cxx", "c", "c++", "cp", "m", "mm"]
        } else {
            &["h", "hpp", "hh", "hxx", "h++", "inl"]
        };
        let mut best: Option<(usize, u32)> = None;
        for ext in wanted {
            if let Some(ids) = self.by_file.get(&format!("{stem}.{ext}")) {
                for &cand in ids {
                    if cand == id {
                        continue;
                    }
                    let Some(s) = self.slot(cand) else { continue };
                    let score = affinity(&s.key, &slot.key);
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, cand));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    pub fn entries(&self, name: &str) -> &[Entry] {
        self.names.get(name).map_or(&[], |v| v.as_slice())
    }
}

/// Number of shared leading path components.
pub fn affinity(a: &str, b: &str) -> usize {
    a.split('/')
        .zip(b.split('/'))
        .take_while(|(x, y)| x == y)
        .count()
}

fn normalize_rel(p: &str) -> Option<String> {
    let p = p.trim().replace('\\', "/");
    if p.is_empty() {
        return None;
    }
    Some(p)
}

fn brace_macros(doc: &Doc) -> Vec<(&str, (u8, u8))> {
    doc.pre
        .macros
        .iter()
        .filter_map(|m| {
            let e = crate::parse::brace_effect(&doc.text, &doc.pp[m.body.clone()]);
            (e != (0, 0)).then(|| (&doc.text[m.name.0 as usize..m.name.1 as usize], e))
        })
        .collect()
}

/// Drop data only needed for open documents.
fn strip(doc: Rc<Doc>) -> Doc {
    let mut d = Rc::try_unwrap(doc).unwrap_or_else(|_| unreachable!());
    d.toks = Vec::new();
    d.pair = Vec::new();
    d.diags = Vec::new();
    d
}
