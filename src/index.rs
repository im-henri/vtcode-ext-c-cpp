//! The workspace index: documents, a global name table of every non-local
//! declaration, include resolution and caches. Declarations are identified by
//! `(document, name offset)` so outline and full parses of the same text agree.
use crate::config::{Config, normalize};
use crate::fast::{HashMap, HashSet};
use crate::parse::{Decl, Doc, Kind, flag, is_cpp_path};
use crate::pp::Env;
use percent_encoding::percent_decode_str;
use std::cell::RefCell;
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
    /// Index into `Index::projects`.
    pub project: u32,
}

/// Sources built together. The host names the project of each source it
/// sends; without that everything is in one unnamed project.
#[derive(Default)]
pub struct Project {
    pub uri: String,
    /// Settings files that apply here.
    settings: Vec<String>,
    pub include_dirs: Vec<String>,
    env: Rc<Env>,
    pub cpp_sources: usize,
    pub c_sources: usize,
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
    /// Changes to the include lines of loaded files.
    lines_rev: u64,
    /// Bumped on every change.
    pub rev: u64,
    pub config: Config,
    /// The first one holds sources without a named project.
    pub projects: Vec<Project>,
    /// What the host resolved a document's includes to: spelling with its
    /// opening quote or bracket, and target URI.
    links: HashMap<String, HashMap<String, String>>,
    /// The project of each named source, also before it is loaded.
    placed: HashMap<String, u32>,
    /// Projects the current request may see: None is all of them.
    view: RefCell<Option<Rc<Vec<bool>>>>,
    views: RefCell<HashMap<u32, (u64, Rc<Vec<bool>>)>>,
    /// Header paths the host listed for include completion.
    pub headers: Vec<String>,
    inc_cache: RefCell<HashMap<u32, (u64, Rc<Vec<Option<u32>>>)>>,
    closure_cache: RefCell<Vec<(u32, u64, Rc<HashSet<u32>>)>>,
    full_cache: RefCell<Vec<(u32, u64, Rc<Doc>)>>,
    includers_cache: RefCell<Option<(u64, Rc<HashMap<u32, Vec<u32>>>)>>,
    /// Macros whose bodies close or open braces, by defining document.
    brace: HashMap<Box<str>, Vec<(u32, (u8, u8))>>,
    /// By project, until a macro with braces comes or goes.
    brace_cache: RefCell<HashMap<u32, Rc<HashMap<Box<str>, (u8, u8)>>>>,
    /// Bytes parsed on demand in the current request.
    pub budget: std::cell::Cell<usize>,
}

pub const NO_DOC: u32 = u32::MAX;

impl Default for Index {
    fn default() -> Self {
        let mut ix = Index {
            slots: Vec::new(),
            by_uri: HashMap::default(),
            by_key: HashMap::default(),
            by_file: HashMap::default(),
            builtin: HashMap::default(),
            names: HashMap::default(),
            members: HashMap::default(),
            files_rev: 0,
            lines_rev: 0,
            rev: 0,
            config: Config::default(),
            brace_cache: Default::default(),
            projects: vec![Project::default()],
            links: HashMap::default(),
            placed: HashMap::default(),
            view: Default::default(),
            views: Default::default(),
            headers: Vec::new(),
            inc_cache: Default::default(),
            closure_cache: Default::default(),
            full_cache: Default::default(),
            includers_cache: Default::default(),
            brace: HashMap::default(),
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
            None => {
                let project = &self.projects[self.project_of(uri) as usize];
                cpp_markers(text) || project.cpp_sources > 0 || project.c_sources == 0
            }
        }
    }

    fn env_for(&self, project: u32) -> Env {
        let mut env = (*self.projects[project as usize].env).clone();
        env.brace_macros = self.brace_macros_for(project);
        env
    }

    // ── Projects ───────────────────────────────────────────────────────

    fn project_of(&self, uri: &str) -> u32 {
        self.placed.get(uri).copied().unwrap_or(0)
    }

    fn project_id(&mut self, uri: &str) -> u32 {
        if let Some(i) = self.projects.iter().position(|p| p.uri == uri) {
            return i as u32;
        }
        self.projects.push(Project {
            uri: uri.to_string(),
            ..Default::default()
        });
        self.projects.len() as u32 - 1
    }

    /// The settings files of a project, as the host found them.
    pub fn set_project(&mut self, uri: &str, settings: Vec<String>) {
        let id = self.project_id(uri);
        self.projects[id as usize].settings = settings;
        self.apply_config();
    }

    /// Include folders of the project a source belongs to.
    pub fn include_dirs(&self, slot: &Slot) -> &[String] {
        &self.projects[slot.project as usize].include_dirs
    }

    /// Note the project of a source and where its includes lead.
    pub fn place(&mut self, uri: &str, project: &str, includes: &[(String, String)]) {
        let id = self.project_id(project);
        let before = self.placed.insert(uri.to_string(), id).unwrap_or(0);
        let links: HashMap<String, String> = includes.iter().cloned().collect();
        let doc = self.id(uri);
        if doc.is_some() && (before != id || self.links.get(uri) != Some(&links)) {
            self.files_rev += 1;
            self.rev += 1;
        }
        self.links.insert(uri.to_string(), links);
        let Some(doc) = doc.filter(|_| before != id) else {
            return;
        };
        self.count_source(uri, before, false);
        self.count_source(uri, id, true);
        if let Some(slot) = self.slots[doc as usize].as_mut() {
            slot.project = id;
            self.brace_cache.borrow_mut().clear();
            // Read again with the settings it is built with.
            if slot.open
                && self.projects[before as usize].env.defines
                    != self.projects[id as usize].env.defines
            {
                let text = slot.doc.text.clone();
                self.update(uri, Some(0), None, &text);
            }
        }
    }

    fn count_source(&mut self, uri: &str, project: u32, add: bool) {
        let project = &mut self.projects[project as usize];
        let count = match is_cpp_path(uri) {
            Some(true)
                if !matches!(
                    uri.rsplit('.').next(),
                    Some("hpp" | "hh" | "hxx" | "h++" | "inl" | "ipp" | "tpp" | "tcc")
                ) =>
            {
                &mut project.cpp_sources
            }
            Some(false) => &mut project.c_sources,
            _ => return,
        };
        *count = if add {
            *count + 1
        } else {
            count.saturating_sub(1)
        };
    }

    /// Show only names of the document's project and of projects connected
    /// to it by includes. Unrelated programs often share names.
    pub fn look_from(&self, uri: Option<&str>) {
        let view = uri
            .and_then(|uri| self.id(uri))
            .and_then(|id| self.view_of(id));
        *self.view.borrow_mut() = view;
    }

    /// Show also what is connected to these documents: a symbol of a library
    /// is used by programs the one in front has nothing to do with.
    pub fn look_also_from(&self, docs: impl Iterator<Item = u32>) {
        for id in docs {
            if self.slot(id).is_none_or(|s| s.builtin.is_some()) {
                continue;
            }
            let Some(mut view) = self.view.borrow().as_deref().cloned() else {
                return;
            };
            let more = self.view_of(id);
            let Some(more) = more else {
                *self.view.borrow_mut() = None;
                return;
            };
            for (a, b) in view.iter_mut().zip(more.iter()) {
                *a |= b;
            }
            *self.view.borrow_mut() = Some(Rc::new(view));
        }
    }

    fn view_of(&self, id: u32) -> Option<Rc<Vec<bool>>> {
        let project = self.slot(id).map_or(0, |s| s.project);
        if self.projects.len() < 3 || project == 0 {
            return None;
        }
        if let Some((rev, view)) = self.views.borrow().get(&project)
            && *rev == self.edges_rev()
        {
            return Some(view.clone());
        }
        let mut edges: HashSet<(u32, u32)> = HashSet::default();
        for (doc, slot) in self.slots.iter().enumerate() {
            let Some(slot) = slot.as_ref().filter(|s| s.builtin.is_none()) else {
                continue;
            };
            for target in self.includes(doc as u32).iter().flatten() {
                let to = self.slot(*target).filter(|s| s.builtin.is_none());
                if let Some(to) = to.filter(|t| t.project != slot.project) {
                    edges.insert((slot.project, to.project));
                }
            }
        }
        let mut view = vec![false; self.projects.len()];
        view[0] = true;
        // What it includes from, and separately who includes from it: two
        // programs that share a library stay apart.
        for forward in [true, false] {
            let mut stack = vec![project];
            let mut seen = HashSet::default();
            while let Some(p) = stack.pop() {
                if seen.insert(p) {
                    view[p as usize] = true;
                    stack.extend(edges.iter().filter_map(|&(a, b)| match forward {
                        true if a == p => Some(b),
                        false if b == p => Some(a),
                        _ => None,
                    }));
                }
            }
        }
        let view = Rc::new(view);
        let mut views = self.views.borrow_mut();
        views.retain(|_, v| v.0 == self.edges_rev());
        views.insert(project, (self.edges_rev(), view.clone()));
        Some(view)
    }

    fn shown(&self) -> impl Fn(&Entry) -> bool + '_ {
        let view = self.view.borrow().clone();
        move |e| {
            view.as_ref().is_none_or(|view| {
                self.slot(e.doc)
                    .is_some_and(|s| s.builtin.is_some() || view[s.project as usize])
            })
        }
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
            self.count_source(&uri, self.project_of(&uri), true);
        }
        let project = self.project_of(&uri);
        self.by_uri.insert(uri.clone(), id);
        let mut slot = Slot {
            uri,
            key,
            doc,
            open,
            builtin,
            conts: Vec::new(),
            rev: self.rev,
            project,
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
                self.brace_cache.borrow_mut().clear();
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
            self.brace_cache.borrow_mut().clear();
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
        let env = self.env_for(self.project_of(uri));
        let doc = Rc::new(Doc::parse(source, cpp, &env, open));
        let doc = if open { doc } else { Rc::new(strip(doc)) };
        self.rev += 1;
        match existing {
            Some(id) => {
                self.unregister(id);
                let rev = self.rev;
                let mut slot = self.slots[id as usize].take().unwrap();
                if slot.doc.pre.includes.len() != doc.pre.includes.len()
                    || (slot.doc.pre.includes.iter().zip(&doc.pre.includes))
                        .any(|(a, b)| a.path != b.path || a.angled != b.angled)
                {
                    self.lines_rev += 1;
                    self.inc_cache.borrow_mut().remove(&id);
                }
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
        self.links.remove(uri);
        if let Some(slot) = self.slots[id as usize].take() {
            self.by_key.remove(&slot.key);
            if let Some(v) = self.by_file.get_mut(slot.file_name()) {
                v.retain(|&d| d != id);
            }
            self.count_source(uri, slot.project, false);
        }
        self.placed.remove(uri);
        self.files_rev += 1;
        self.rev += 1;
        self.full_cache.borrow_mut().retain(|e| e.0 != id);
    }

    fn apply_config(&mut self) {
        let mut changed = Vec::new();
        for project in &mut self.projects {
            // Without named projects every settings file applies.
            let only = (!project.uri.is_empty()).then_some(project.settings.as_slice());
            project.include_dirs = self.config.include_dirs(only);
            let defines = self.config.defines(only);
            changed.push(defines != *project.env.defines);
            if defines != *project.env.defines {
                project.env = Rc::new(Env {
                    defines: Rc::new(defines),
                    ..Default::default()
                });
            }
        }
        self.files_rev += 1;
        self.rev += 1;
        // Open documents are re-evaluated with the new defines.
        let open: Vec<(String, String)> = self
            .slots
            .iter()
            .flatten()
            .filter(|s| s.open && changed[s.project as usize])
            .map(|s| (s.uri.clone(), s.doc.text.clone()))
            .collect();
        for (uri, text) in open {
            self.update(&uri, Some(0), None, &text);
        }
    }

    /// Macros whose bodies close or open braces, the project's own first.
    fn brace_macros_for(&self, project: u32) -> Rc<HashMap<Box<str>, (u8, u8)>> {
        if let Some(found) = self.brace_cache.borrow().get(&project) {
            return found.clone();
        }
        let own = |e: &&(u32, (u8, u8))| self.slot(e.0).is_some_and(|s| s.project == project);
        let found: HashMap<_, _> = self
            .brace
            .iter()
            .filter_map(|(name, v)| {
                let e = v.iter().find(own).or(v.first())?;
                Some((name.clone(), e.1))
            })
            .collect();
        let found = Rc::new(found);
        self.brace_cache.borrow_mut().insert(project, found.clone());
        found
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
        let env = self.env_for(slot.project);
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

    /// Sources the current request may see.
    pub fn workspace_docs(&self) -> impl Iterator<Item = (u32, &Slot)> {
        let view = self.view.borrow().clone();
        self.slots.iter().enumerate().filter_map(move |(i, s)| {
            s.as_ref()
                .filter(|s| s.builtin.is_none())
                .filter(|s| view.as_ref().is_none_or(|v| v[s.project as usize]))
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
        if let Some(target) = self
            .links
            .get(&slot.uri)
            .and_then(|links| links.get(&format!("{}{rel}", if angled { '<' } else { '"' })))
            && let Some(id) = self.id(target)
        {
            return Some(id);
        }
        let dir = slot.dir();
        if !angled && let Some(&id) = self.by_key.get(&normalize(&format!("{dir}/{rel}"))) {
            return Some(id);
        }
        for inc in &self.projects[slot.project as usize].include_dirs {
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
                let s = self.slot(id).filter(|s| s.project == slot.project)?;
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

    /// Changes when any include may lead elsewhere.
    fn edges_rev(&self) -> u64 {
        self.files_rev + self.lines_rev
    }

    /// Documents reachable through includes, including `id` itself and,
    /// for a source file, its header's includes.
    pub fn closure(&self, id: u32) -> Rc<HashSet<u32>> {
        let rev = self.edges_rev();
        if let Some(e) = self
            .closure_cache
            .borrow()
            .iter()
            .find(|e| e.0 == id && e.1 == rev)
        {
            return e.2.clone();
        }
        let mut seen = HashSet::default();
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
            && *rev == self.edges_rev()
        {
            return m.clone();
        }
        let mut map: HashMap<u32, Vec<u32>> = HashMap::default();
        for (id, slot) in self.slots.iter().enumerate() {
            let id = id as u32;
            if slot.as_ref().is_none_or(|s| s.builtin.is_some()) {
                continue;
            }
            for t in self.includes(id).iter().flatten() {
                map.entry(*t).or_default().push(id);
            }
        }
        let m = Rc::new(map);
        *self.includers_cache.borrow_mut() = Some((self.edges_rev(), m.clone()));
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
                    let Some(s) = self.slot(cand).filter(|s| s.project == slot.project) else {
                        continue;
                    };
                    let score = affinity(&s.key, &slot.key);
                    if best.is_none_or(|b| score > b.0) {
                        best = Some((score, cand));
                    }
                }
            }
        }
        best.map(|b| b.1)
    }

    pub fn entries(&self, name: &str) -> impl Iterator<Item = &Entry> {
        self.names
            .get(name)
            .into_iter()
            .flatten()
            .filter(self.shown_ref())
    }

    /// Declarations in a class, namespace or, for `""`, at file level.
    pub fn members_of(&self, container: &str) -> impl Iterator<Item = &Entry> {
        self.members
            .get(container)
            .into_iter()
            .flatten()
            .filter(self.shown_ref())
    }

    /// Every name with its declarations.
    pub fn all_names(&self) -> impl Iterator<Item = (&str, impl Iterator<Item = &Entry>)> {
        self.names
            .iter()
            .map(|(name, v)| (&**name, v.iter().filter(self.shown_ref())))
    }

    fn shown_ref(&self) -> impl Fn(&&Entry) -> bool + '_ {
        let shown = self.shown();
        move |e| shown(e)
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
