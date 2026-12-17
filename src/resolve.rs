//! Name lookup and a small type evaluator over the index. Resolved
//! ("canonical") type names are fully qualified with a leading `::`.
use crate::index::{Entry, Index};
use crate::lex::{self, K, Tok};
use crate::parse::{Decl, Doc, Kind, NONE, SK, flag};
use crate::types::{Ty, template_params};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub type Map = HashMap<String, Ty>;

/// A declaration in a specific parse of a document.
#[derive(Clone)]
pub struct D {
    pub doc: Rc<Doc>,
    pub id: u32,
    pub idx: u32,
}

impl D {
    pub fn decl(&self) -> &Decl {
        &self.doc.decls[self.idx as usize]
    }
    pub fn name(&self) -> &str {
        self.doc.name(self.decl())
    }
    pub fn kind(&self) -> Kind {
        self.decl().kind
    }
    pub fn entry(&self) -> Entry {
        Entry {
            doc: self.id,
            off: self.decl().name.0,
        }
    }
    pub fn container(&self) -> String {
        self.doc.decl_container(self.decl())
    }
    pub fn full_name(&self) -> String {
        let c = self.container();
        if c.is_empty() {
            self.name().to_string()
        } else {
            format!("{c}::{}", self.name())
        }
    }
    pub fn loc(&self) -> Loc {
        Loc {
            id: self.id,
            doc: self.doc.clone(),
            off: self.decl().name.0,
        }
    }
    pub fn same(&self, o: &D) -> bool {
        self.id == o.id && self.decl().name.0 == o.decl().name.0
    }
}

/// Where a name is looked up.
#[derive(Clone)]
pub struct Loc {
    pub id: u32,
    pub doc: Rc<Doc>,
    pub off: u32,
}

pub struct R<'a> {
    pub ix: &'a Index,
    depth: Cell<u32>,
    pub steps: Cell<u32>,
    /// Using-directives by (document, scope, index): the namespace they
    /// name, or None while it is being resolved. A directive's own lookup
    /// must not consult it again.
    usings: std::cell::RefCell<std::collections::HashMap<(u32, u32, usize), Option<String>>>,
}

const MAX_DEPTH: u32 = 40;

fn type_like(k: Kind) -> bool {
    k.is_type() || matches!(k, Kind::Namespace | Kind::NamespaceAlias | Kind::Using)
}

/// Struct-like guard that restores the recursion depth.
struct Guard<'r>(&'r Cell<u32>);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

impl<'a> R<'a> {
    pub fn new(ix: &'a Index) -> Self {
        R {
            ix,
            depth: Cell::new(0),
            steps: Cell::new(0),
            usings: Default::default(),
        }
    }

    fn enter(&self) -> Option<Guard<'_>> {
        let d = self.depth.get();
        let s = self.steps.get();
        if d >= MAX_DEPTH || s > 200_000 {
            return None;
        }
        // Out of budget: every lookup comes back empty, so callers finish
        // quickly with what they have instead of the host stopping them.
        if s % 256 == 255 && crate::low_fuel() {
            self.steps.set(200_001);
            return None;
        }
        self.steps.set(s + 1);
        self.depth.set(d + 1);
        Some(Guard(&self.depth))
    }

    // ── Declarations ───────────────────────────────────────────────────

    pub fn d(&self, e: Entry) -> Option<D> {
        let slot = self.ix.slot(e.doc)?;
        if let Some(i) = slot.doc.decl_index_at(e.off) {
            return Some(D {
                doc: slot.doc.clone(),
                id: e.doc,
                idx: i,
            });
        }
        let full = self.ix.full(e.doc)?;
        let i = full.decl_index_at(e.off)?;
        Some(D {
            doc: full,
            id: e.doc,
            idx: i,
        })
    }

    pub fn loc(&self, id: u32, off: u32) -> Option<Loc> {
        let slot = self.ix.slot(id)?;
        let doc = if slot.doc.full {
            slot.doc.clone()
        } else {
            self.ix.full(id)?
        };
        Some(Loc { id, doc, off })
    }

    /// Global declarations named `name` whose container is `container`.
    pub fn in_container(&self, container: &str, name: &str) -> Vec<D> {
        let mut out = Vec::new();
        for &e in self.ix.entries(name) {
            if self.ix.container(e) == Some(container)
                && let Some(d) = self.d(e)
            {
                out.push(d);
            }
        }
        out
    }

    /// Prefer definitions over forward declarations, and documents in the
    /// include closure of `from`.
    pub fn rank(&self, mut v: Vec<D>, from: Option<u32>) -> Vec<D> {
        if v.len() < 2 {
            return v;
        }
        let closure = from.map(|f| self.ix.closure(f));
        v.sort_by_key(|d| {
            let decl = d.decl();
            let fwd = decl.has(flag::FORWARD) as u8;
            let outside = closure.as_ref().is_some_and(|c| !c.contains(&d.id)) as u8;
            let builtin = self.ix.slot(d.id).is_some_and(|s| s.builtin.is_some()) as u8;
            (outside, fwd, builtin)
        });
        v
    }

    // ── Unqualified lookup ─────────────────────────────────────────────

    pub fn lookup(&self, name: &str, loc: &Loc) -> Vec<D> {
        let Some(_g) = self.enter() else {
            return Vec::new();
        };
        let doc = &loc.doc;
        let mut s = doc.scope_at(loc.off);
        while s != NONE {
            let sc = &doc.scopes[s as usize];
            let local = matches!(sc.kind, SK::Function | SK::Block | SK::Lambda);
            let mut out = Vec::new();
            for &di in &sc.decls {
                let d = &doc.decls[di as usize];
                if doc.name(d) != name || d.has(flag::FRIEND) {
                    continue;
                }
                if local && d.name.0 > loc.off && d.kind != Kind::Parameter {
                    continue;
                }
                out.push(D {
                    doc: doc.clone(),
                    id: loc.id,
                    idx: di,
                });
            }
            if !out.is_empty() {
                return self.follow(out, loc);
            }
            match sc.kind {
                SK::Class => out = self.member_lookup(&doc.container(s), name),
                SK::Function
                    if sc.owner != NONE && !doc.decls[sc.owner as usize].qual.is_empty() =>
                {
                    out = self.member_lookup(&doc.container(s), name)
                }
                SK::Namespace | SK::File => {
                    // `namespace a::b::c {` is one scope: search `a::b::c`,
                    // then `a::b` and `a` before the enclosing scope.
                    let mut c = doc.container(s);
                    let stop = if sc.parent == NONE {
                        String::new()
                    } else {
                        doc.container(sc.parent)
                    };
                    loop {
                        out = self.in_container(&c, name);
                        if !out.is_empty() || c.len() <= stop.len() {
                            break;
                        }
                        match c.rfind("::") {
                            Some(i) if c[..i].len() > stop.len() => c.truncate(i),
                            _ => break,
                        }
                    }
                }
                _ => {}
            }
            if !out.is_empty() {
                return self.follow(self.rank(out, Some(loc.id)), loc);
            }
            for (i, u) in sc.usings.iter().enumerate() {
                if let Some(ns) = self.using_target(loc, s, i, u) {
                    out.extend(self.in_container(&ns, name));
                }
            }
            if !out.is_empty() {
                return self.follow(self.rank(out, Some(loc.id)), loc);
            }
            s = sc.parent;
        }
        // Names from headers that are not parsed in this context.
        let out: Vec<D> = self
            .ix
            .entries(name)
            .iter()
            .filter(|e| self.ix.container(**e) == Some(""))
            .filter_map(|&e| self.d(e))
            .collect();
        self.follow(self.rank(out, Some(loc.id)), loc)
    }

    /// The namespace named by a using-directive, resolved once per request.
    pub fn using_target(&self, loc: &Loc, scope: u32, i: usize, text: &str) -> Option<String> {
        let key = (loc.id, scope, i);
        if let Some(known) = self.usings.borrow().get(&key) {
            return known.clone();
        }
        self.usings.borrow_mut().insert(key, None);
        let ns = self.namespace(text, loc);
        self.usings.borrow_mut().insert(key, ns.clone());
        ns
    }

    /// Replace using-declarations with what they name.
    fn follow(&self, v: Vec<D>, loc: &Loc) -> Vec<D> {
        if !v.iter().any(|d| d.kind() == Kind::Using) {
            return v;
        }
        let mut out = Vec::new();
        for d in v {
            if d.kind() == Kind::Using {
                let target = self.qualified(&d.decl().ty, &d.loc());
                if target.is_empty() {
                    out.push(d);
                } else {
                    out.extend(target);
                }
            } else {
                out.push(d);
            }
        }
        let _ = loc;
        out
    }

    /// The full name of a namespace written at `loc` (`std`, `a::b`).
    pub fn namespace(&self, text: &str, loc: &Loc) -> Option<String> {
        let text = text.trim();
        if let Some(abs) = text.strip_prefix("::") {
            return Some(abs.to_string());
        }
        let ds = self.qualified(text, loc);
        let d = ds
            .iter()
            .find(|d| matches!(d.kind(), Kind::Namespace | Kind::NamespaceAlias))?;
        if d.kind() == Kind::NamespaceAlias {
            let _g = self.enter()?;
            return self.namespace(&d.decl().ty, &d.loc());
        }
        Some(d.full_name())
    }

    /// Lookup of `a::b::c` written at `loc`.
    pub fn qualified(&self, path: &str, loc: &Loc) -> Vec<D> {
        let Some(_g) = self.enter() else {
            return Vec::new();
        };
        let path = path.trim();
        let (abs, path) = match path.strip_prefix("::") {
            Some(p) => (true, p),
            None => (false, path),
        };
        let segs: Vec<&str> = path.split("::").map(str::trim).collect();
        if segs.iter().any(|s| s.is_empty()) {
            return Vec::new();
        }
        let (last, quals) = segs.split_last().unwrap();
        if quals.is_empty() {
            return if abs {
                self.follow(self.in_container("", last), loc)
            } else {
                self.lookup(last, loc)
            };
        }
        let Some(container) = self.scope_path(quals, abs, loc) else {
            return Vec::new();
        };
        let mut out = self.member_lookup(&container, last);
        if out.is_empty() && (container == "std" || container.starts_with("std::")) {
            out = self.in_container("", last);
        }
        self.follow(self.rank(out, Some(loc.id)), loc)
    }

    /// Full container name for qualifier segments.
    fn scope_path(&self, quals: &[&str], abs: bool, loc: &Loc) -> Option<String> {
        let first = strip_targs(quals[0]);
        let mut cur = if abs {
            self.in_container("", first)
        } else {
            self.lookup(first, loc)
        }
        .into_iter()
        .find(|d| type_like(d.kind()))?;
        let mut full = self.scope_name(&cur)?;
        for q in &quals[1..] {
            let q = strip_targs(q);
            cur = self
                .member_lookup(&full, q)
                .into_iter()
                .find(|d| type_like(d.kind()))?;
            full = self.scope_name(&cur)?;
        }
        Some(full)
    }

    /// The container name a type or namespace declaration opens.
    fn scope_name(&self, d: &D) -> Option<String> {
        match d.kind() {
            Kind::NamespaceAlias => self.namespace(&d.decl().ty, &d.loc()),
            Kind::Typedef | Kind::Alias => {
                let t = self.canon(&Ty::parse(&d.decl().ty), &d.loc(), &Map::new());
                t.name.strip_prefix("::").map(str::to_string)
            }
            _ => Some(d.full_name()),
        }
    }

    /// Members named `name` of a class or namespace, including base classes.
    pub fn member_lookup(&self, full: &str, name: &str) -> Vec<D> {
        let mut seen = HashSet::new();
        self.member_lookup_in(full, name, &mut seen)
    }

    fn member_lookup_in(&self, full: &str, name: &str, seen: &mut HashSet<String>) -> Vec<D> {
        if !seen.insert(full.to_string()) || seen.len() > 32 {
            return Vec::new();
        }
        let out = self.in_container(full, name);
        if !out.is_empty() {
            return out;
        }
        // Inline namespaces and anonymous namespaces are found through
        // their parents already. Base classes:
        for b in self.bases(full) {
            let bn = b.name.trim_start_matches("::").to_string();
            let found = self.member_lookup_in(&bn, name, seen);
            if !found.is_empty() {
                return found;
            }
        }
        out
    }

    // ── Records ────────────────────────────────────────────────────────

    /// Record (or enum) declarations with this full name, definitions first.
    pub fn records(&self, full: &str) -> Vec<D> {
        let (container, name) = match full.rsplit_once("::") {
            Some((c, n)) => (c, n),
            None => ("", full),
        };
        let v: Vec<D> = self
            .in_container(container, name)
            .into_iter()
            .filter(|d| d.kind().is_record() || d.kind() == Kind::Enum)
            .collect();
        self.rank(v, None)
    }

    pub fn record(&self, full: &str) -> Option<D> {
        let v = self.records(full);
        v.iter()
            .find(|d| !d.decl().has(flag::FORWARD))
            .or(v.first())
            .cloned()
    }

    /// Canonical base classes of a record, without template binding.
    pub fn bases(&self, full: &str) -> Vec<Ty> {
        let Some(rec) = self.record(full) else {
            return Vec::new();
        };
        self.bases_of(&rec, &Map::new())
    }

    pub fn bases_of(&self, rec: &D, map: &Map) -> Vec<Ty> {
        let Some(_g) = self.enter() else {
            return Vec::new();
        };
        let d = rec.decl();
        if !d.kind.is_record() || d.ty.is_empty() {
            return Vec::new();
        }
        let loc = rec.loc();
        split_top(&d.ty, ',')
            .into_iter()
            .map(|b| {
                let words: Vec<&str> = b.split_whitespace().collect();
                let mut s = b.trim();
                for w in &words {
                    if matches!(*w, "public" | "private" | "protected" | "virtual") {
                        s = s.trim_start().strip_prefix(*w).unwrap_or(s);
                    }
                }
                s.trim().trim_end_matches("...").to_string()
            })
            .filter(|b| !b.is_empty())
            .map(|b| self.canon(&Ty::parse(&b), &loc, map))
            .filter(|t| t.name.starts_with("::"))
            .collect()
    }

    /// Template parameter binding for a record used with `args`.
    pub fn binding(&self, rec: &D, args: &[Ty]) -> Map {
        let mut map = Map::new();
        let d = rec.decl();
        if d.tparams.is_empty() {
            return map;
        }
        let loc = rec.loc();
        for (i, (name, default)) in template_params(&d.tparams).into_iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            let t = match args.get(i) {
                Some(a) => a.clone(),
                None => match default {
                    Some(def) => self.canon(&Ty::parse(&def), &loc, &map),
                    None => continue,
                },
            };
            map.insert(name, t);
        }
        map
    }

    /// Record declaration and template binding of a canonical type.
    pub fn record_of(&self, t: &Ty) -> Option<(D, Map)> {
        let full = t.name.strip_prefix("::")?;
        let rec = self.record(full)?;
        let map = self.binding(&rec, &t.args);
        Some((rec, map))
    }

    // ── Types ──────────────────────────────────────────────────────────

    /// Resolve a type written at `loc` to canonical form, expanding
    /// typedefs and aliases and substituting template parameters.
    pub fn canon(&self, ty: &Ty, loc: &Loc, map: &Map) -> Ty {
        let Some(_g) = self.enter() else {
            return ty.clone();
        };
        let mut t = ty.subst(map);
        if t.value
            || t.func
            || t.name.is_empty()
            || t.is_builtin()
            || t.name.starts_with("decltype")
        {
            t.args = t
                .args
                .iter()
                .map(|a| self.canon(a, loc, &Map::new()))
                .collect();
            return t;
        }
        // Resolve the name.
        let segs: Vec<&str> = t.name.trim_start_matches("::").split("::").collect();
        let abs = t.name.starts_with("::");
        let target = if segs.len() == 1 {
            if abs {
                self.in_container("", segs[0])
            } else {
                self.lookup(segs[0], loc)
            }
            .into_iter()
            .find(|d| type_like(d.kind()))
        } else {
            let (last, quals) = segs.split_last().unwrap();
            self.scope_path(quals, abs, loc).and_then(|c| {
                let v = self.member_lookup(&c, last);
                let v = if v.is_empty() && c.starts_with("std") {
                    self.in_container("", last)
                } else {
                    v
                };
                v.into_iter().find(|d| type_like(d.kind()))
            })
        };
        let Some(d) = target else {
            t.args = t
                .args
                .iter()
                .map(|a| self.canon(a, loc, &Map::new()))
                .collect();
            return t;
        };
        let args: Vec<Ty> = t
            .args
            .iter()
            .map(|a| self.canon(a, loc, &Map::new()))
            .collect();
        match d.kind() {
            Kind::Typedef | Kind::Alias => {
                // Members of a class template see the qualifier's binding.
                let mut m = Map::new();
                if !t.qargs.is_empty() {
                    let c = d.container();
                    if let Some(rec) = self.record(&c) {
                        let qargs: Vec<Ty> = t
                            .qargs
                            .iter()
                            .map(|a| self.canon(a, loc, &Map::new()))
                            .collect();
                        m = self.binding(&rec, &qargs);
                    }
                } else {
                    // A member alias used inside its class template keeps the
                    // caller's binding.
                    m = map.clone();
                }
                if d.decl().has(flag::TEMPLATE) {
                    for (i, (name, _)) in template_params(&d.decl().tparams).into_iter().enumerate()
                    {
                        if let Some(a) = args.get(i) {
                            m.insert(name, a.clone());
                        }
                    }
                }
                let under = Ty::parse(&d.decl().ty);
                if under.name == t.name.trim_start_matches("::") && under.args.is_empty() {
                    return t;
                }
                let mut r = self.canon(&under, &d.loc(), &m);
                r.ptr += t.ptr;
                r.is_ref |= t.is_ref;
                r.is_const |= t.is_const;
                r
            }
            Kind::TemplateParam => t,
            Kind::Using => {
                let mut target = Ty::parse(&d.decl().ty);
                target.args = args;
                target.ptr = t.ptr;
                target.is_ref = t.is_ref;
                target.is_const = t.is_const;
                if target.name == t.name {
                    return t;
                }
                self.canon(&target, &d.loc(), &Map::new())
            }
            _ => Ty {
                name: format!("::{}", d.full_name()),
                args,
                qargs: Vec::new(),
                ptr: t.ptr,
                is_ref: t.is_ref,
                is_const: t.is_const,
                at: None,
                func: false,
                value: false,
            },
        }
    }

    /// Type of a value declaration, or the return type of a function.
    pub fn type_of(&self, d: &D, map: &Map) -> Ty {
        let Some(_g) = self.enter() else {
            return Ty::default();
        };
        let decl = d.decl();
        let loc = d.loc();
        match decl.kind {
            Kind::Enumerator => {
                let c = d.container();
                let enum_name = if decl.qual.is_empty() {
                    c
                } else if c.ends_with(&*decl.qual) {
                    c
                } else {
                    format!("{c}::{}", decl.qual)
                };
                return Ty::named(&format!("::{}", enum_name.trim_start_matches("::")));
            }
            Kind::Constructor => {
                return Ty::named(&format!("::{}", d.container()));
            }
            k if k.is_type() || k == Kind::Namespace => {
                return self.canon(&Ty::named(&d.full_name()), &loc, map);
            }
            _ => {}
        }
        let declared = Ty::parse(&decl.ty);
        if !declared.name.contains("auto") && !(decl.has(flag::BINDING)) {
            return self.canon(&declared, &loc, map);
        }
        // Deduced types.
        if decl.init.1 <= decl.init.0 {
            return declared;
        }
        let init = d.doc.slice(decl.init);
        let iloc = Loc {
            id: d.id,
            doc: d.doc.clone(),
            off: decl.init.0,
        };
        let mut t = if decl.has(flag::RANGE_FOR) {
            let range = self.eval(init, &iloc).unwrap_or_default();
            self.element(&range)
        } else {
            let text = init.trim();
            let text = text
                .strip_prefix('{')
                .and_then(|x| x.strip_suffix('}'))
                .unwrap_or(text);
            self.eval(text, &iloc).unwrap_or_default()
        };
        if decl.has(flag::BINDING) {
            t = self.binding_element(&t.value_type(), decl.aux as usize);
        }
        if t.is_unknown() {
            return declared;
        }
        let mut out = t.value_type();
        out.ptr = out.ptr.max(declared.ptr);
        out.is_ref = declared.is_ref;
        out.is_const |= declared.is_const;
        out
    }

    /// Element type of iterating over `range`.
    pub fn element(&self, range: &Ty) -> Ty {
        if range.ptr > 0 {
            return range.deref().unwrap();
        }
        if range.name == "::std::initializer_list" {
            return range.args.first().cloned().unwrap_or_default();
        }
        if let Some(it) = self.call_member(range, "begin", 0) {
            return self.deref_iter(&it);
        }
        if let Some(v) = self.member_type(range, "value_type") {
            return v;
        }
        Ty::default()
    }

    pub fn deref_iter(&self, it: &Ty) -> Ty {
        if it.ptr > 0 {
            return it.deref().unwrap();
        }
        self.call_member(it, "operator*", 0).unwrap_or_default()
    }

    fn binding_element(&self, t: &Ty, i: usize) -> Ty {
        if t.ptr > 0 {
            return t.deref().unwrap();
        }
        match t.name.as_str() {
            "::std::pair" | "::std::tuple" => return t.args.get(i).cloned().unwrap_or_default(),
            "::std::array" => return t.args.first().cloned().unwrap_or_default(),
            _ => {}
        }
        let Some((rec, map)) = self.record_of(t) else {
            return Ty::default();
        };
        let full = rec.full_name();
        let fields: Vec<D> = self
            .ix
            .members
            .get(full.as_str())
            .into_iter()
            .flatten()
            .filter_map(|&e| self.d(e))
            .filter(|d| d.kind() == Kind::Field && !d.decl().has(flag::STATIC))
            .collect();
        let mut fields = fields;
        fields.sort_by_key(|d| (d.id, d.decl().name.0));
        fields
            .get(i)
            .map(|f| self.type_of(f, &map))
            .unwrap_or_default()
    }

    /// A member type alias of a record type (`value_type`).
    pub fn member_type(&self, t: &Ty, name: &str) -> Option<Ty> {
        let (rec, map) = self.record_of(t)?;
        let d = self
            .member_lookup(&rec.full_name(), name)
            .into_iter()
            .find(|d| d.kind().is_type())?;
        Some(self.canon(&Ty::named(name), &d.loc(), &map))
    }

    /// Return type of calling member `name` with `argc` arguments.
    pub fn call_member(&self, t: &Ty, name: &str, argc: usize) -> Option<Ty> {
        let (ms, map) = self.members_named(t, name);
        let f = pick_overload(&ms, argc, t.is_const)?;
        let r = self.type_of(&f, &map);
        (!r.is_unknown()).then_some(r)
    }

    /// Members named `name` of a canonical class type, with the binding of
    /// the class that declares them.
    pub fn members_named(&self, t: &Ty, name: &str) -> (Vec<D>, Map) {
        let mut seen = HashSet::new();
        self.members_named_in(t, name, &mut seen)
    }

    fn members_named_in(&self, t: &Ty, name: &str, seen: &mut HashSet<String>) -> (Vec<D>, Map) {
        let Some(_g) = self.enter() else {
            return (Vec::new(), Map::new());
        };
        let Some((rec, map)) = self.record_of(t) else {
            return (Vec::new(), Map::new());
        };
        let full = rec.full_name();
        if !seen.insert(full.clone()) {
            return (Vec::new(), Map::new());
        }
        let own = self.in_container(&full, name);
        if !own.is_empty() {
            return (own, map);
        }
        for b in self.bases_of(&rec, &map) {
            let r = self.members_named_in(&b, name, seen);
            if !r.0.is_empty() {
                return r;
            }
        }
        (Vec::new(), Map::new())
    }

    /// All members of a canonical class type, bases included. Derived
    /// declarations hide base ones of the same name.
    pub fn all_members(&self, t: &Ty) -> Vec<(D, Map, u8)> {
        let mut out: Vec<(D, Map, u8)> = Vec::new();
        let mut names: HashSet<String> = HashSet::new();
        let mut seen = HashSet::new();
        self.all_members_in(t, 0, &mut out, &mut names, &mut seen);
        out
    }

    fn all_members_in(
        &self,
        t: &Ty,
        depth: u8,
        out: &mut Vec<(D, Map, u8)>,
        names: &mut HashSet<String>,
        seen: &mut HashSet<String>,
    ) {
        let Some(_g) = self.enter() else { return };
        let Some((rec, map)) = self.record_of(t) else {
            return;
        };
        let full = rec.full_name();
        if !seen.insert(full.clone()) || depth > 12 {
            return;
        }
        let mut here: Vec<D> = self
            .ix
            .members
            .get(full.as_str())
            .into_iter()
            .flatten()
            .filter_map(|&e| self.d(e))
            .collect();
        here.sort_by_key(|d| (d.id, d.decl().name.0));
        let mut added = HashSet::new();
        for d in here {
            let n = d.name().to_string();
            if names.contains(&n) && !added.contains(&n) {
                continue;
            }
            added.insert(n);
            out.push((d, map.clone(), depth));
        }
        names.extend(added);
        for b in self.bases_of(&rec, &map) {
            self.all_members_in(&b, depth + 1, out, names, seen);
        }
    }

    /// Enclosing class of a position: inside a class body or an
    /// out-of-line member function.
    pub fn enclosing_class(&self, loc: &Loc) -> Option<String> {
        let doc = &loc.doc;
        let mut s = doc.scope_at(loc.off);
        while s != NONE {
            let sc = &doc.scopes[s as usize];
            match sc.kind {
                SK::Class => return Some(doc.container(s)),
                SK::Function
                    if sc.owner != NONE && !doc.decls[sc.owner as usize].qual.is_empty() =>
                {
                    let c = doc.container(s);
                    // The qualifier may name a typedef'd class.
                    let ds = self.qualified(&c, loc);
                    if let Some(d) = ds.iter().find(|d| d.kind().is_record()) {
                        return Some(d.full_name());
                    }
                    return Some(c);
                }
                _ => {}
            }
            s = sc.parent;
        }
        None
    }

    // ── Expressions ────────────────────────────────────────────────────

    /// Type of an expression written at `loc`.
    pub fn eval(&self, text: &str, loc: &Loc) -> Option<Ty> {
        let Some(_g) = self.enter() else { return None };
        let toks = lex::lex(text).toks;
        if toks.is_empty() {
            return None;
        }
        let mut e = Eval {
            r: self,
            src: text,
            toks: &toks,
            i: 0,
            loc,
        };
        let v = e.expr()?;
        e.value(v)
    }

    /// What an expression ending just before a member operator names.
    pub fn eval_value(&self, text: &str, loc: &Loc) -> Option<V> {
        let Some(_g) = self.enter() else { return None };
        let toks = lex::lex(text).toks;
        if toks.is_empty() {
            return None;
        }
        let mut e = Eval {
            r: self,
            src: text,
            toks: &toks,
            i: 0,
            loc,
        };
        e.expr()
    }
}

/// What a primary expression or a qualified name denotes.
#[derive(Clone)]
pub enum V {
    Val(Ty),
    Funcs(Vec<D>, Map, Ty),
    Type(Ty),
    Ns(String),
}

struct Eval<'e, 'a> {
    r: &'e R<'a>,
    src: &'e str,
    toks: &'e [Tok],
    i: usize,
    loc: &'e Loc,
}

impl<'e> Eval<'e, '_> {
    fn s(&self, i: usize) -> &str {
        self.toks.get(i).map_or("", |t| t.text(self.src))
    }
    fn at(&self) -> &str {
        self.s(self.i)
    }
    fn close_of(&self, open: usize) -> usize {
        let (o, c) = match self.s(open) {
            "(" => ("(", ")"),
            "[" => ("[", "]"),
            "{" => ("{", "}"),
            "<" => ("<", ">"),
            _ => return open + 1,
        };
        let mut depth = 0i32;
        let mut j = open;
        while j < self.toks.len() {
            let s = self.s(j);
            if s == o {
                depth += 1;
            } else if s == c {
                depth -= 1;
                if depth == 0 {
                    return j;
                }
            } else if o == "<" && matches!(s, ";" | "{" | "}") {
                return open;
            } else if o == "<" && matches!(s, "(" | "[") {
                j = self.close_of(j);
            }
            j += 1;
        }
        self.toks.len()
    }
    fn argc(&self, open: usize, close: usize) -> usize {
        if close <= open + 1 {
            return 0;
        }
        let mut n = 1;
        let mut j = open + 1;
        while j < close {
            match self.s(j) {
                "(" | "[" | "{" => j = self.close_of(j),
                "," => n += 1,
                _ => {}
            }
            j += 1;
        }
        n
    }

    fn value(&self, v: V) -> Option<Ty> {
        match v {
            V::Val(t) => Some(t),
            V::Type(t) => Some(t),
            _ => None,
        }
    }

    fn expr(&mut self) -> Option<V> {
        let v = self.unary()?;
        // Binary operators: comparisons are bool, others keep the left type.
        let s = self.at().to_string();
        match s.as_str() {
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => Some(V::Val(Ty::named("bool"))),
            "?" => {
                self.i += 1;
                self.expr()
            }
            _ => Some(v),
        }
    }

    fn unary(&mut self) -> Option<V> {
        match self.at() {
            "*" => {
                self.i += 1;
                let v = self.unary()?;
                let t = self.value(v)?;
                if t.ptr > 0 {
                    return Some(V::Val(t.deref().unwrap()));
                }
                let r = self.r.call_member(&t.value_type(), "operator*", 0)?;
                Some(V::Val(r))
            }
            "&" => {
                self.i += 1;
                let v = self.unary()?;
                let mut t = self.value(v)?;
                t.is_ref = false;
                t.ptr += 1;
                Some(V::Val(t))
            }
            "!" | "not" => {
                self.i += 1;
                self.unary();
                Some(V::Val(Ty::named("bool")))
            }
            "-" | "+" | "~" | "++" | "--" => {
                self.i += 1;
                self.unary()
            }
            "new" => {
                self.i += 1;
                if self.at() == "(" {
                    self.i = self.close_of(self.i) + 1;
                }
                let start = self.i;
                if start >= self.toks.len() {
                    return None;
                }
                let mut j = start;
                while j < self.toks.len() && !matches!(self.s(j), "(" | "{" | "[" | ";") {
                    if self.s(j) == "<" {
                        j = self.close_of(j);
                    }
                    j += 1;
                }
                let j = j.min(self.toks.len());
                let text = &self.src
                    [self.toks[start].start as usize..self.toks[j.max(start + 1) - 1].end as usize];
                let mut t = self.r.canon(&Ty::parse(text), self.loc, &Map::new());
                t.ptr += 1;
                self.i = j;
                Some(V::Val(t))
            }
            "sizeof" | "alignof" | "_Alignof" => Some(V::Val(Ty::named("size_t"))),
            "static_cast" | "dynamic_cast" | "reinterpret_cast" | "const_cast" | "bit_cast"
                if self.s(self.i + 1) == "<" =>
            {
                let open = self.i + 1;
                let close = self.close_of(open);
                let text = &self.src
                    [self.toks.get(open + 1)?.start as usize..self.toks.get(close)?.start as usize];
                let t = self.r.canon(&Ty::parse(text), self.loc, &Map::new());
                self.i = close + 1;
                if self.at() == "(" {
                    self.i = self.close_of(self.i) + 1;
                }
                self.postfix(V::Val(t))
            }
            "(" => {
                let open = self.i;
                let close = self.close_of(open);
                let inner = self.inner_text(open, close);
                // A C-style cast `(T)x` when the parenthesized text is a type
                // and an operand follows.
                let next = self.s(close + 1);
                let operand_follows = !next.is_empty()
                    && (self.toks[close + 1].kind == K::Ident
                        || matches!(next, "(" | "*" | "&" | "!" | "-" | "~")
                        || self.toks[close + 1].kind == K::Number);
                if operand_follows && let Some(t) = self.as_type(inner) {
                    self.i = close + 1;
                    let _ = self.unary();
                    return Some(V::Val(t));
                }
                let v = self.r.eval_value(
                    inner,
                    &Loc {
                        off: self.loc.off,
                        ..self.loc.clone()
                    },
                );
                self.i = close + 1;
                self.postfix(v?)
            }
            _ => {
                let v = self.primary()?;
                self.postfix(v)
            }
        }
    }

    fn inner_text(&self, open: usize, close: usize) -> &'e str {
        match (self.toks.get(open), self.toks.get(close)) {
            (Some(a), Some(b)) if b.start >= a.end => &self.src[a.end as usize..b.start as usize],
            (Some(a), None) => &self.src[a.end as usize..],
            _ => "",
        }
    }

    /// The text as a type when its first name is a known type.
    fn as_type(&self, text: &str) -> Option<Ty> {
        let t = Ty::parse(text);
        if t.is_unknown() {
            return None;
        }
        if t.is_builtin() {
            return Some(t);
        }
        let c = self.r.canon(&t, self.loc, &Map::new());
        let first = t
            .name
            .trim_start_matches("::")
            .split("::")
            .next()
            .unwrap_or("");
        let looks = c.name.starts_with("::")
            && self
                .r
                .lookup(first, self.loc)
                .iter()
                .any(|d| type_like(d.kind()));
        looks.then_some(c)
    }

    fn primary(&mut self) -> Option<V> {
        let tok = *self.toks.get(self.i)?;
        let s = tok.text(self.src);
        match tok.kind {
            K::Number => {
                self.i += 1;
                let lower = s.to_ascii_lowercase();
                let is_hex = lower.starts_with("0x");
                let name = if !is_hex && (lower.contains('.') || lower.contains('e'))
                    || lower.ends_with('f') && !is_hex
                {
                    if lower.ends_with('f') {
                        "float"
                    } else {
                        "double"
                    }
                } else if lower.ends_with("ull") || lower.ends_with("llu") {
                    "unsigned long long"
                } else if lower.ends_with("ll") {
                    "long long"
                } else if lower.ends_with("ul") || lower.ends_with("lu") {
                    "unsigned long"
                } else if lower.ends_with('u') {
                    "unsigned int"
                } else if lower.ends_with('l') {
                    "long"
                } else {
                    "int"
                };
                return Some(V::Val(Ty::named(name)));
            }
            K::Str => {
                self.i += 1;
                while self.toks.get(self.i).is_some_and(|t| t.kind == K::Str) {
                    self.i += 1;
                }
                if s.ends_with("\"s") {
                    return Some(V::Val(Ty::named("::std::string")));
                }
                if s.ends_with("\"sv") {
                    return Some(V::Val(Ty::named("::std::string_view")));
                }
                let mut t = Ty::named(if s.starts_with('L') {
                    "wchar_t"
                } else {
                    "char"
                });
                t.is_const = true;
                t.ptr = 1;
                return Some(V::Val(t));
            }
            K::Char => {
                self.i += 1;
                return Some(V::Val(Ty::named("char")));
            }
            _ => {}
        }
        match s {
            "true" | "false" => {
                self.i += 1;
                return Some(V::Val(Ty::named("bool")));
            }
            "nullptr" => {
                self.i += 1;
                return Some(V::Val(Ty::named("std::nullptr_t")));
            }
            "this" => {
                self.i += 1;
                let c = self.r.enclosing_class(self.loc)?;
                let mut t = Ty::named(&format!("::{c}"));
                // A class template's own name binds its parameters to themselves.
                t.ptr = 1;
                return Some(V::Val(t));
            }
            "[" => {
                // Lambda: skip captures, params and body.
                self.i = self.close_of(self.i) + 1;
                if self.at() == "<" {
                    self.i = self.close_of(self.i) + 1;
                }
                if self.at() == "(" {
                    self.i = self.close_of(self.i) + 1;
                }
                while !matches!(self.at(), "{" | "") {
                    self.i += 1;
                }
                if self.at() == "{" {
                    self.i = self.close_of(self.i) + 1;
                }
                return Some(V::Val(Ty::named("<lambda>")));
            }
            _ => {}
        }
        if tok.kind != K::Ident && s != "::" {
            return None;
        }
        // Qualified name with optional template arguments on each segment.
        let mut path = String::new();
        let mut targs_text: Option<&str>;
        let mut qargs_text: Option<&str> = None;
        if s == "::" {
            path.push_str("::");
            self.i += 1;
        }
        loop {
            let t = self.toks.get(self.i)?;
            if t.kind != K::Ident {
                return None;
            }
            path.push_str(t.text(self.src));
            self.i += 1;
            targs_text = None;
            if self.at() == "<" {
                let close = self.close_of(self.i);
                if close > self.i && close < self.toks.len() {
                    targs_text = Some(self.inner_text(self.i, close));
                    self.i = close + 1;
                }
            }
            if self.at() == "::"
                && self
                    .toks
                    .get(self.i + 1)
                    .is_some_and(|t| t.kind == K::Ident)
            {
                path.push_str("::");
                qargs_text = targs_text;
                self.i += 1;
                continue;
            }
            break;
        }
        let parse_args = |text: Option<&str>| -> Vec<Ty> {
            text.map(|a| {
                split_top(a, ',')
                    .into_iter()
                    .map(|x| self.r.canon(&Ty::parse(&x), self.loc, &Map::new()))
                    .collect()
            })
            .unwrap_or_default()
        };
        let targs = parse_args(targs_text);
        let qargs = parse_args(qargs_text);
        let found = if path.contains("::") {
            // Members of a class template see the qualifier's binding.
            self.r.qualified(&path, self.loc)
        } else {
            self.r.lookup(&path, self.loc)
        };
        if found.is_empty() {
            return None;
        }
        let first = &found[0];
        let kind = first.kind();
        if kind.is_function() {
            let funcs: Vec<D> = found
                .into_iter()
                .filter(|d| d.kind().is_function())
                .collect();
            let mut map = Map::new();
            if !qargs.is_empty()
                && let Some(rec) = self.r.record(&funcs[0].container())
            {
                map = self.r.binding(&rec, &qargs);
            }
            let mut tt = Ty::default();
            tt.args = targs;
            return Some(V::Funcs(funcs, map, tt));
        }
        if type_like(kind) && kind != Kind::Namespace && kind != Kind::NamespaceAlias {
            let mut t = Ty::named(&path);
            t.args = targs;
            t.qargs = qargs;
            let c = self.r.canon(&t, self.loc, &Map::new());
            return Some(V::Type(c));
        }
        if matches!(kind, Kind::Namespace | Kind::NamespaceAlias) {
            return Some(V::Ns(first.full_name()));
        }
        let mut map = Map::new();
        if kind == Kind::Field
            && let Some(c) = self.r.enclosing_class(self.loc)
            && let Some(rec) = self.r.record(&c)
        {
            // Inside the class: its own parameters stay as written.
            let _ = rec;
            map = Map::new();
        }
        Some(V::Val(self.r.type_of(first, &map)))
    }

    fn call(&mut self, v: V) -> Option<V> {
        let open = self.i;
        let close = self.close_of(open);
        let argc = self.argc(open, close);
        let args_text = self.inner_text(open, close).to_string();
        self.i = close + 1;
        match v {
            V::Funcs(fs, map, targs) => {
                let f = pick_overload(&fs, argc, false)?;
                let mut map = map;
                let d = f.decl();
                if d.has(flag::TEMPLATE) && !d.tparams.is_empty() {
                    let params = template_params(&d.tparams);
                    for (i, (name, _)) in params.iter().enumerate() {
                        if let Some(a) = targs.args.get(i) {
                            map.insert(name.clone(), a.clone());
                        }
                    }
                    // Simple deduction: a parameter written as `T`, `T&`,
                    // `const T&` or `T*` binds T to the argument's type.
                    let ptys = crate::resolve::params(&d.sig);
                    let args = split_top(&args_text, ',');
                    for (pi, p) in ptys.iter().enumerate() {
                        let pt = Ty::parse(&p.ty);
                        if pt.args.is_empty()
                            && params.iter().any(|(n, _)| *n == pt.name)
                            && !map.contains_key(&pt.name)
                            && let Some(a) = args.get(pi)
                            && let Some(mut at) = self.r.eval(a, self.loc)
                        {
                            at.is_ref = false;
                            if pt.ptr > 0 {
                                at = at.deref().unwrap_or(at);
                            }
                            at.is_const = false;
                            map.insert(pt.name.clone(), at);
                        }
                    }
                }
                Some(V::Val(self.r.type_of(&f, &map)))
            }
            V::Type(t) => Some(V::Val(t)),
            V::Val(t) => {
                if t.func {
                    return Some(V::Val(Ty::parse(&t.name)));
                }
                let r = self.r.call_member(&t.value_type(), "operator()", argc)?;
                Some(V::Val(r))
            }
            V::Ns(_) => None,
        }
    }

    fn postfix(&mut self, mut v: V) -> Option<V> {
        loop {
            match self.at() {
                "(" => v = self.call(v)?,
                "{" if matches!(v, V::Type(_)) => {
                    self.i = self.close_of(self.i) + 1;
                    if let V::Type(t) = v {
                        v = V::Val(t);
                    }
                }
                "[" => {
                    let close = self.close_of(self.i);
                    self.i = close + 1;
                    let t = self.value(v)?;
                    v = if t.ptr > 0 {
                        V::Val(t.deref().unwrap())
                    } else {
                        V::Val(self.r.call_member(&t.value_type(), "operator[]", 1)?)
                    };
                }
                "." | "->" => {
                    let arrow = self.at() == "->";
                    self.i += 1;
                    if self.at() == "template" {
                        self.i += 1;
                    }
                    let mut t = self.value(v)?;
                    if arrow {
                        t = if t.ptr > 0 {
                            t.deref().unwrap()
                        } else {
                            let p = self.r.call_member(&t.value_type(), "operator->", 0)?;
                            p.deref().unwrap_or(p)
                        };
                    }
                    let name = self
                        .toks
                        .get(self.i)
                        .filter(|t| t.kind == K::Ident)?
                        .text(self.src)
                        .to_string();
                    self.i += 1;
                    let mut targs = Vec::new();
                    if self.at() == "<" {
                        let close = self.close_of(self.i);
                        if close > self.i && close < self.toks.len() {
                            targs = split_top(self.inner_text(self.i, close), ',')
                                .into_iter()
                                .map(|x| self.r.canon(&Ty::parse(&x), self.loc, &Map::new()))
                                .collect();
                            self.i = close + 1;
                        }
                    }
                    let base = t.value_type();
                    let (ms, map) = self.r.members_named(&base, &name);
                    let first = ms.first()?.clone();
                    if first.kind().is_function() {
                        let mut tt = Ty::default();
                        tt.args = targs;
                        tt.is_const = t.is_const;
                        let fs: Vec<D> =
                            ms.into_iter().filter(|d| d.kind().is_function()).collect();
                        v = V::Funcs(fs, map, tt);
                    } else {
                        let mut ft = self.r.type_of(&first, &map);
                        if t.is_const && ft.ptr == 0 {
                            ft.is_const = true;
                        }
                        v = V::Val(ft);
                    }
                }
                "++" | "--" => self.i += 1,
                _ => return Some(v),
            }
        }
    }
}

/// Pick the overload accepting `argc` arguments, preferring const methods on
/// const objects.
pub fn pick_overload(fs: &[D], argc: usize, is_const: bool) -> Option<D> {
    let fits = |d: &D| {
        let (min, max) = arity(&d.decl().sig);
        min <= argc && argc <= max
    };
    let mut cands: Vec<&D> = fs
        .iter()
        .filter(|d| d.kind().is_function() && fits(d))
        .collect();
    if cands.is_empty() {
        cands = fs.iter().filter(|d| d.kind().is_function()).collect();
    }
    if cands.len() > 1 {
        let want_const = is_const;
        if let Some(d) = cands
            .iter()
            .find(|d| d.decl().has(flag::CONST_METHOD) == want_const)
        {
            return Some((*d).clone());
        }
    }
    cands.first().map(|d| (*d).clone())
}

pub struct Param {
    pub text: String,
    pub ty: String,
    pub name: String,
    pub default: bool,
}

/// Parameters of a signature text `(int a, char* b = nullptr)`.
pub fn params(sig: &str) -> Vec<Param> {
    let inner = sig.trim();
    let inner = inner.strip_prefix('(').unwrap_or(inner);
    let inner = match inner.rfind(')') {
        Some(i) => &inner[..i],
        None => inner,
    };
    if inner.trim().is_empty() || inner.trim() == "void" {
        return Vec::new();
    }
    split_top(inner, ',')
        .into_iter()
        .map(|p| {
            let text = p.trim().to_string();
            let (head, default) = match find_top(&text, '=') {
                Some(i) => (text[..i].trim().to_string(), true),
                None => (text.clone(), false),
            };
            let toks = lex::lex(&head).toks;
            // The name is the last identifier that is not part of the type.
            let mut name = String::new();
            let mut ty = head.clone();
            let last_ident = toks.iter().rposition(|t| t.kind == K::Ident);
            if let Some(li) = last_ident {
                let t = toks[li];
                let word = t.text(&head);
                let idents = toks
                    .iter()
                    .filter(|t| {
                        t.kind == K::Ident
                            && !crate::parse::is_type_keyword(t.text(&head))
                            && !matches!(
                                t.text(&head),
                                "const"
                                    | "volatile"
                                    | "struct"
                                    | "class"
                                    | "enum"
                                    | "union"
                                    | "typename"
                                    | "unsigned"
                                    | "signed"
                            )
                    })
                    .count();
                let after_scope = li > 0 && toks[li - 1].text(&head) == "::";
                let in_parens = toks[..li].iter().any(|t| t.text(&head) == "(");
                let fnptr = in_parens && toks.get(li + 1).is_some_and(|t| t.text(&head) == ")");
                if !crate::parse::is_type_keyword(word)
                    && !after_scope
                    && (idents >= 2 || fnptr)
                    && !matches!(word, "const" | "volatile")
                {
                    name = word.to_string();
                    let before = &head[..t.start as usize];
                    let rest = &head[t.end as usize..];
                    ty = format!("{}{}", before.trim_end(), rest.trim());
                }
            }
            Param {
                text,
                ty: ty.trim().to_string(),
                name,
                default,
            }
        })
        .collect()
}

/// Minimum and maximum argument counts.
pub fn arity(sig: &str) -> (usize, usize) {
    let ps = params(sig);
    let variadic = ps.last().is_some_and(|p| p.text.contains("..."));
    let min = ps
        .iter()
        .filter(|p| !p.default && !p.text.contains("..."))
        .count();
    let max = if variadic { usize::MAX } else { ps.len() };
    (min, max)
}

/// Split at top-level separators, ignoring nested brackets.
pub fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    let mut in_str: Option<char> = None;
    let mut prev = '\0';
    for c in s.chars() {
        if let Some(q) = in_str {
            cur.push(c);
            if c == q && prev != '\\' {
                in_str = None;
            }
            prev = c;
            continue;
        }
        match c {
            '"' | '\'' => in_str = Some(c),
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            _ => {}
        }
        if c == sep && depth == 0 {
            out.push(std::mem::take(&mut cur).trim().to_string());
        } else {
            cur.push(c);
        }
        prev = c;
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn find_top(s: &str, ch: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            c if c == ch && depth == 0 => {
                // Not part of `==`, `<=`, `>=` or `!=`.
                let b = s.as_bytes();
                let prev = if i > 0 { b[i - 1] } else { 0 };
                let next = b.get(i + 1).copied().unwrap_or(0);
                if ch == '=' && (next == b'=' || matches!(prev, b'=' | b'<' | b'>' | b'!')) {
                    continue;
                }
                return Some(i);
            }
            _ => {}
        }
    }
    None
}

fn strip_targs(s: &str) -> &str {
    s.split('<').next().unwrap_or(s).trim()
}
