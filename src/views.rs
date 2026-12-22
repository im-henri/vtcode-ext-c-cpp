//! Sidebar views: outline, class explorer, calls, uses and includes.
use crate::fast::HashSet;
use crate::features::{enclosing_function, find_references, signature};
use crate::index::Entry;
use crate::lex::K;
use crate::parse::{Doc, Kind, NONE, SK, flag};
use crate::resolve::{D, Map, R};
use crate::server::{Server, Target};
use crate::types::Ty;
use serde_json::{Value, json};
use vtcode_extension_api::language::Look;

pub fn view(s: &Server, method: &str, params: &Value) -> Option<Value> {
    let view = params["view"].as_str().unwrap_or("outline");
    // The host shows a view's `vtcode/sidebar` rows (the document) above its
    // `vtcode/inspect` rows (the cursor): each view answers only one of them.
    let rows = match (method, view) {
        ("vtcode/sidebar", "outline") => outline(s, params),
        ("vtcode/sidebar", "includes") => includes(s, params),
        ("vtcode/sidebar", "files") => files_view(s),
        ("vtcode/inspect", "class") => class_view(s, params),
        ("vtcode/inspect", "calls") => calls_view(s, params),
        ("vtcode/inspect", "uses") => uses_view(s, params),
        _ => Vec::new(),
    };
    Some(Value::Array(rows))
}

fn kind_of(k: Kind) -> &'static str {
    match k {
        Kind::Namespace | Kind::NamespaceAlias => "module",
        Kind::Class
        | Kind::Struct
        | Kind::Union
        | Kind::Enum
        | Kind::Typedef
        | Kind::Alias
        | Kind::Concept => "module",
        k if k.is_function() => "function",
        Kind::Macro => "code",
        Kind::Enumerator => "number",
        Kind::Field => "signal",
        Kind::Parameter | Kind::TemplateParam => "parameter",
        _ => "symbol",
    }
}

fn source_line(doc: &Doc, off: u32) -> String {
    let l = doc.lines.line_of(off);
    let t = doc.lines.text(&doc.text, l).trim_end_matches(['\r', '\n']);
    if t.len() > 1000 || t.chars().any(|c| c.is_control() && c != '\t') {
        return String::new();
    }
    t.to_string()
}

fn row_for(s: &Server, d: &D, label: Option<String>, depth: u8) -> Value {
    let decl = d.decl();
    let mut v = json!({
        "label": label.unwrap_or_else(|| d.name().to_string()),
        "kind": kind_of(decl.kind),
        "detail": detail_of(d),
    });
    if depth > 0 {
        v["depth"] = json!(depth);
    }
    if let Some(loc) = s.location_of(d) {
        v["location"] = loc;
        let line = source_line(&d.doc, decl.name.0);
        if !line.is_empty() {
            v["sourceLine"] = json!(line);
        }
    }
    v
}

fn detail_of(d: &D) -> String {
    let decl = d.decl();
    match decl.kind {
        k if k.is_function() => {
            let ret = if decl.ty.is_empty() {
                String::new()
            } else {
                format!(" → {}", decl.ty)
            };
            format!("{}{ret}", compact_sig(&decl.sig))
        }
        Kind::Namespace => "namespace".into(),
        k if k.is_record() => {
            if decl.ty.is_empty() {
                decl.kind.label().into()
            } else {
                format!("{} : {}", decl.kind.label(), decl.ty)
            }
        }
        Kind::Enum => "enum".into(),
        Kind::Macro => "macro".into(),
        _ => decl.ty.to_string(),
    }
}

fn compact_sig(sig: &str) -> String {
    if sig.len() <= 48 {
        return sig.to_string();
    }
    let n = crate::resolve::params(sig).len();
    format!("({n} params)")
}

fn section(label: &str, detail: String) -> Value {
    json!({"kind": "section", "label": label, "detail": detail})
}

// ── Outline ────────────────────────────────────────────────────────────

fn no_file() -> Vec<Value> {
    vec![json!({"kind": "info", "label": "Open a C or C++ file"})]
}

/// The last trail token, from this view or one sharing its trail.
fn trail_token(params: &Value) -> Option<&str> {
    params["trail"]
        .as_array()
        .and_then(|t| t.last())
        .and_then(|t| t.as_str())
}

fn outline(s: &Server, params: &Value) -> Vec<Value> {
    let Some((id, doc)) = s.doc(params) else {
        return no_file();
    };
    let mut rows = Vec::new();
    if !doc.pre.includes.is_empty() {
        rows.push(json!({"kind": "section", "label": "Includes", "detail": doc.pre.includes.len().to_string(), "collapsed": doc.pre.includes.len() > 8}));
        let targets = s.ix.includes(id);
        for (i, inc) in doc.pre.includes.iter().enumerate() {
            let found = targets.get(i).copied().flatten();
            let mut v = json!({
                "label": inc.path,
                "kind": if found.is_some() { "file" } else { "warning" },
                "detail": match found.and_then(|t| s.ix.slot(t)) { Some(sl) if sl.builtin.is_some() => "standard library".to_string(), Some(_) => String::new(), None => "not found".to_string() },
                "location": {"uri": s.uri(id), "range": doc.lines.range(&doc.text, inc.span.0, inc.span.1)},
            });
            v["sourceLine"] = json!(source_line(&doc, inc.span.0));
            rows.push(v);
        }
    }
    let macros: Vec<&crate::pp::Macro> = doc.pre.macros.iter().filter(|m| !m.guard).collect();
    if !macros.is_empty() {
        rows.push(json!({"kind": "section", "label": "Macros", "detail": macros.len().to_string(), "collapsed": macros.len() > 12}));
        for m in macros {
            if let Some(i) = doc.decl_index_at(m.name.0) {
                rows.push(row_for(
                    s,
                    &D {
                        doc: doc.clone(),
                        id,
                        idx: i,
                    },
                    None,
                    0,
                ));
            }
        }
    }
    let mut decl_rows = Vec::new();
    for (i, d) in doc.decls.iter().enumerate() {
        if doc.is_local(d)
            || matches!(
                d.kind,
                Kind::Parameter | Kind::TemplateParam | Kind::Using | Kind::Macro
            )
            || d.has(flag::FRIEND)
        {
            continue;
        }
        let depth = nesting(&doc, d.scope).min(6) as u8;
        let label = if d.qual.is_empty() || d.kind == Kind::Enumerator {
            doc.name(d).to_string()
        } else {
            format!("{}::{}", d.qual, doc.name(d))
        };
        decl_rows.push(row_for(
            s,
            &D {
                doc: doc.clone(),
                id,
                idx: i as u32,
            },
            Some(label),
            depth,
        ));
        if decl_rows.len() >= 3500 {
            break;
        }
    }
    if !decl_rows.is_empty() {
        rows.push(section("Declarations", decl_rows.len().to_string()));
        rows.extend(decl_rows);
    }
    rows
}

fn nesting(doc: &Doc, mut scope: u32) -> usize {
    let mut n = 0;
    while scope != NONE {
        let sc = &doc.scopes[scope as usize];
        if matches!(sc.kind, SK::Class | SK::Namespace | SK::Enum) {
            n += 1;
        }
        scope = sc.parent;
    }
    n
}

// ── Includes ───────────────────────────────────────────────────────────

fn includes(s: &Server, params: &Value) -> Vec<Value> {
    let Some((id, doc)) = s.doc(params) else {
        return no_file();
    };
    let mut rows = Vec::new();
    let targets = s.ix.includes(id);
    rows.push(section("Includes", doc.pre.includes.len().to_string()));
    for (i, inc) in doc.pre.includes.iter().enumerate() {
        let found = targets
            .get(i)
            .copied()
            .flatten()
            .and_then(|t| s.ix.slot(t).map(|sl| (t, sl)));
        let mut v = json!({"label": inc.path, "kind": "file"});
        match found {
            Some((_, sl)) if sl.builtin.is_some() => v["detail"] = json!("standard library"),
            Some((_, sl)) => {
                v["detail"] = json!(format!("{} declarations", sl.doc.decls.len()));
                v["location"] = json!({"uri": sl.uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}});
            }
            None => {
                v["kind"] = json!("warning");
                v["detail"] = json!("not found");
            }
        }
        rows.push(v);
    }
    let includers = s.ix.includers();
    let by: Vec<u32> = includers.get(&id).cloned().unwrap_or_default();
    rows.push(section("Included by", by.len().to_string()));
    for d in by.iter().take(500) {
        if let Some(sl) = s.ix.slot(*d) {
            rows.push(json!({"label": sl.display_name(), "kind": "file", "detail": crate::index::path_key(&sl.uri),
                "location": {"uri": sl.uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}}}));
        }
    }
    let closure = s.ix.closure(id);
    let ws = closure
        .iter()
        .filter(|d| s.ix.slot(**d).is_some_and(|sl| sl.builtin.is_none()))
        .count();
    rows.push(json!({"kind": "info", "label": "Transitively includes", "detail": format!("{} workspace files", ws.saturating_sub(1))}));
    if let Some(summary) = s.ix.config.summary() {
        rows.push(json!({"kind": "info", "label": "Build configuration", "detail": summary}));
        rows.push(json!({"kind": "info", "label": "Include paths", "detail": s.ix.slot(id).map_or(0, |sl| s.ix.include_dirs(sl).len()).to_string()}));
    } else {
        rows.push(json!({"kind": "info", "label": "Build configuration", "detail": "none (add compile_commands.json)"}));
    }
    rows
}

// ── Class explorer ─────────────────────────────────────────────────────

/// The class at the cursor: a class name, or the type of a value.
pub fn class_at(s: &Server, r: &R, params: &Value) -> Option<D> {
    let trail = trail_token(params);
    if let Some(tok) = trail.and_then(|t| t.strip_prefix("class:")) {
        return r.record(tok);
    }
    // From the calls view: the class of a method.
    if let Some(f) = trail
        .and_then(|t| t.strip_prefix("fn:"))
        .and_then(|t| decode_entry(s, r, t))
    {
        return r.record(&f.container());
    }
    let (id, doc, off) = s.at(params)?;
    let syms = match s.target(id, &doc, off) {
        Target::Syms(_, syms) => syms,
        _ => Vec::new(),
    };
    if let Some(d) = syms.first() {
        if d.kind().is_record() {
            return r.record(&d.full_name()).or(Some(d.clone()));
        }
        if (d.kind().is_function() || d.kind() == Kind::Field)
            && let Some(rec) = r.record(&d.container())
        {
            return Some(rec);
        }
        let mut t = r.type_of(d, &Map::default());
        while t.ptr > 0 {
            t = t.deref().unwrap();
        }
        if let Some(rec) = r.record(t.name.trim_start_matches("::")) {
            // Smart pointers and containers: the workspace class they hold.
            if s.ix.slot(rec.id).is_some_and(|sl| sl.builtin.is_some()) {
                for a in &t.args {
                    if let Some(inner) = r.record(a.name.trim_start_matches("::"))
                        && s.ix.slot(inner.id).is_some_and(|sl| sl.builtin.is_none())
                    {
                        return Some(inner);
                    }
                }
            }
            return Some(rec);
        }
    }
    // The class whose body or method the cursor is in.
    let loc = crate::resolve::Loc {
        id,
        doc: doc.clone(),
        off,
    };
    let c = r.enclosing_class(&loc)?;
    r.record(&c)
}

fn class_view(s: &Server, params: &Value) -> Vec<Value> {
    let r = s.r();
    let Some(rec) = class_at(s, &r, params) else {
        return vec![
            json!({"kind": "info", "label": "Place the cursor on a class, object or method"}),
        ];
    };
    let trail_len = params["trail"].as_array().map_or(0, |t| t.len());
    let full = rec.full_name();
    let mut rows = Vec::new();
    let mut head = row_for(s, &rec, Some(full.clone()), 0);
    head["kind"] = json!("focus");
    rows.push(head);
    if trail_len > 0 {
        rows.push(json!({"kind": "history", "label": "Back", "navigation": {"back": 1}}));
    }
    // Bases.
    let bases = r.bases_of(&rec, &Map::default());
    if !bases.is_empty() {
        rows.push(section("Bases", bases.len().to_string()));
        for b in bases {
            let name = b.name.trim_start_matches("::").to_string();
            let mut v = json!({"label": b.display(), "kind": "upstream", "navigation": {"push": format!("class:{name}")}});
            if let Some(brec) = r.record(&name)
                && let Some(loc) = s.location_of(&brec)
            {
                v["location"] = loc;
            }
            rows.push(v);
        }
    }
    // Members grouped by kind, then inherited ones.
    let members = r.all_members(&Ty::named(&format!("::{full}")));
    let groups: [(&str, fn(Kind) -> bool); 4] = [
        ("Types", |k: Kind| k.is_type()),
        ("Fields", |k: Kind| {
            matches!(k, Kind::Field | Kind::Variable)
        }),
        ("Constructors", |k: Kind| {
            matches!(k, Kind::Constructor | Kind::Destructor)
        }),
        ("Methods", |k: Kind| {
            matches!(k, Kind::Method | Kind::Function)
        }),
    ];
    for (title, pred) in groups {
        let mut own: Vec<&(D, Map, u8)> = members
            .iter()
            .filter(|(d, _, depth)| *depth == 0 && pred(d.kind()) && !d.decl().has(flag::FRIEND))
            .collect();
        // One row per member: the declaration in the class, which carries
        // `virtual` and `override`, before an out-of-line definition.
        own.sort_by_key(|(d, _, _)| !d.decl().qual.is_empty());
        let mut seen = HashSet::default();
        own.retain(|(d, _, _)| {
            seen.insert((
                d.name().to_string(),
                crate::features::normalize_sig(&d.decl().sig),
            ))
        });
        if own.is_empty() {
            continue;
        }
        rows.push(section(title, own.len().to_string()));
        for (d, _, _) in own {
            let mut v = row_for(s, d, None, 0);
            let decl = d.decl();
            let access = match decl.access {
                crate::parse::Access::Public => "",
                crate::parse::Access::Protected => "protected ",
                crate::parse::Access::Private => "private ",
            };
            let mut flags = String::new();
            if decl.has(flag::STATIC) {
                flags.push_str("static ");
            }
            if decl.has(flag::VIRTUAL) || decl.has(flag::OVERRIDE) {
                flags.push_str(if decl.has(flag::OVERRIDE) {
                    "override "
                } else {
                    "virtual "
                });
            }
            v["detail"] = json!(format!("{access}{flags}{}", detail_of(d)));
            rows.push(v);
        }
    }
    let inherited: Vec<&(D, Map, u8)> = members
        .iter()
        .filter(|(d, _, depth)| {
            *depth > 0 && !matches!(d.kind(), Kind::Constructor | Kind::Destructor)
        })
        .collect();
    if !inherited.is_empty() {
        rows.push(json!({"kind": "section", "label": "Inherited", "detail": inherited.len().to_string(), "collapsed": true}));
        for (d, _, _) in inherited.into_iter().take(800) {
            let mut v = row_for(s, d, None, 0);
            v["detail"] = json!(format!("from {} · {}", d.container(), detail_of(d)));
            rows.push(v);
        }
    }
    // Derived classes.
    let derived = s.derived();
    let subs: Vec<Entry> = derived.get(&full).cloned().unwrap_or_default();
    if !subs.is_empty() {
        rows.push(section("Derived", subs.len().to_string()));
        for e in subs {
            let Some(d) = r.d(e) else { continue };
            let mut v = row_for(s, &d, Some(d.full_name()), 0);
            v["kind"] = json!("downstream");
            v["navigation"] = json!({"push": format!("class:{}", d.full_name())});
            rows.push(v);
        }
    }
    rows
}

// ── Calls ──────────────────────────────────────────────────────────────

pub fn function_at(s: &Server, r: &R, params: &Value) -> Option<D> {
    if let Some(tok) = trail_token(params).and_then(|t| t.strip_prefix("fn:")) {
        return decode_entry(s, r, tok);
    }
    let (id, doc, off) = s.at(params)?;
    if let Target::Syms(_, syms) = s.target(id, &doc, off)
        && let Some(d) = syms.into_iter().find(|d| d.kind().is_function())
    {
        return Some(
            s.group(r, &d)
                .into_iter()
                .find(|g| g.decl().has(flag::DEF))
                .unwrap_or(d),
        );
    }
    enclosing_function(&doc, id, off)
}

fn encode_entry(s: &Server, d: &D) -> String {
    format!("{}#{}", s.uri(d.id), d.decl().name.0)
}

fn decode_entry(s: &Server, r: &R, tok: &str) -> Option<D> {
    let (uri, off) = tok.rsplit_once('#')?;
    let id = s.ix.id(uri)?;
    r.d(Entry {
        doc: id,
        off: off.parse().ok()?,
    })
}

/// Functions called from a function body.
fn callees(s: &Server, r: &R, f: &D) -> Vec<(D, u32, u32)> {
    let Some(doc) = s.ix.full(f.id) else {
        return Vec::new();
    };
    let Some(decl) = doc.decl_at(f.decl().name.0) else {
        return Vec::new();
    };
    if decl.body == NONE || !decl.has(flag::DEF) {
        return Vec::new();
    }
    let body = &doc.scopes[decl.body as usize];
    let (a, b) = (body.start, body.end);
    let mut out: Vec<(D, u32, u32)> = Vec::new();
    let start = doc.toks.partition_point(|t| t.start < a);
    for i in start..doc.toks.len() {
        let t = doc.toks[i];
        if t.start > b {
            break;
        }
        if t.kind != K::Ident {
            continue;
        }
        let next = doc.toks.get(i + 1).map_or("", |t| t.text(&doc.text));
        if next != "(" && next != "<" {
            continue;
        }
        let found = s.resolve(r, f.id, &doc, t);
        let Some(c) = found.into_iter().find(|d| d.kind().is_function()) else {
            continue;
        };
        let c = s
            .group(r, &c)
            .into_iter()
            .find(|g| g.decl().has(flag::DEF))
            .unwrap_or(c);
        if !out.iter().any(|(x, _, _)| x.same(&c)) {
            out.push((c, t.start, t.end));
        }
        if out.len() > 300 {
            break;
        }
    }
    out
}

fn calls_view(s: &Server, params: &Value) -> Vec<Value> {
    let r = s.r();
    let Some(f) = function_at(s, &r, params) else {
        return vec![json!({"kind": "info", "label": "Place the cursor in or on a function"})];
    };
    let trail_len = params["trail"].as_array().map_or(0, |t| t.len());
    let mut rows = Vec::new();
    let mut head = row_for(
        s,
        &f,
        Some(
            signature(&r, &f, &Map::default())
                .lines()
                .last()
                .unwrap_or("")
                .to_string(),
        ),
        0,
    );
    head["kind"] = json!("focus");
    rows.push(head);
    if trail_len > 0 {
        rows.push(json!({"kind": "history", "label": "Back", "navigation": {"back": 1}}));
    }
    // Callers.
    let (refs, mut partial) = find_references(s, &r, f.id, std::slice::from_ref(&f), false);
    let mut callers: Vec<(D, Vec<(u32, u32, u32)>)> = Vec::new();
    for group in refs.chunk_by(|a, b| a.id == b.id) {
        // Finding the caller parses the file again if it left the cache.
        if crate::low_fuel() {
            partial = true;
            break;
        }
        let Some(doc) = s.ix.full(group[0].id) else {
            continue;
        };
        for x in group {
            let Some(c) = enclosing_function(&doc, x.id, x.start) else {
                continue;
            };
            match callers.iter_mut().find(|(d, _)| d.same(&c)) {
                Some((_, v)) => v.push((x.id, x.start, x.end)),
                None => callers.push((c, vec![(x.id, x.start, x.end)])),
            }
        }
    }
    rows.push(section(
        "Called by",
        format!("{}{}", callers.len(), if partial { "+" } else { "" }),
    ));
    let expanded: HashSet<String> = params["expanded"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    for (c, sites) in &callers {
        let key = format!("in:{}", encode_entry(s, c));
        let mut v = row_for(s, c, None, 0);
        v["kind"] = json!("upstream");
        v["detail"] = json!(format!(
            "{} · {}",
            if sites.len() == 1 {
                "1 call".to_string()
            } else {
                format!("{} calls", sites.len())
            },
            c.container()
        ));
        v["navigation"] = json!({"push": format!("fn:{}", encode_entry(s, c))});
        v["branch"] = json!(key);
        rows.push(v);
        if expanded.contains(&key) {
            for &(did, a, b) in sites {
                if let (Some(loc), Some(doc)) = (s.location(did, a, b), s.ix.full(did)) {
                    let line = source_line(&doc, a);
                    rows.push(json!({"label": line.trim(), "kind": "reference", "depth": 1, "location": loc, "sourceLine": line}));
                }
            }
        }
    }
    // Callees.
    let out = callees(s, &r, &f);
    rows.push(section("Calls", out.len().to_string()));
    for (c, a, b) in out {
        let mut v = row_for(s, &c, None, 0);
        v["kind"] = json!("downstream");
        v["navigation"] = json!({"push": format!("fn:{}", encode_entry(s, &c))});
        if s.location_of(&c).is_none()
            && let Some(loc) = s.location(f.id, a, b)
        {
            // Standard library: show the call site.
            v["location"] = loc;
            v["detail"] = json!(format!("{} · standard library", detail_of(&c)));
        }
        rows.push(v);
    }
    rows
}

// ── Uses ───────────────────────────────────────────────────────────────

/// What the uses view is about: a class or function chosen in a view sharing
/// this trail, or the name under the cursor.
pub fn symbols_at(s: &Server, r: &R, params: &Value) -> Vec<D> {
    let chosen = match trail_token(params) {
        Some(t) if t.starts_with("class:") => r.record(&t["class:".len()..]),
        Some(t) if t.starts_with("fn:") => decode_entry(s, r, &t["fn:".len()..]),
        _ => None,
    };
    if let Some(d) = chosen {
        return vec![d];
    }
    let Some((id, doc, off)) = s.at(params) else {
        return Vec::new();
    };
    match s.target(id, &doc, off) {
        Target::Syms(_, syms) => syms,
        _ => Vec::new(),
    }
}

fn uses_view(s: &Server, params: &Value) -> Vec<Value> {
    let r = s.r();
    // A class or function chosen in a view sharing this trail.
    let trail = trail_token(params);
    let from_trail = match trail {
        Some(t) if t.starts_with("class:") => r.record(&t["class:".len()..]),
        Some(t) if t.starts_with("fn:") => decode_entry(s, &r, &t["fn:".len()..]),
        _ => None,
    };
    let (id, syms) = match from_trail {
        Some(d) => (d.id, vec![d]),
        None => {
            let Some((id, doc, off)) = s.at(params) else {
                return no_file();
            };
            let Target::Syms(tok, syms) = s.target(id, &doc, off) else {
                return vec![json!({"kind": "info", "label": "Place the cursor on a name"})];
            };
            if syms.is_empty() {
                return vec![
                    json!({"kind": "info", "label": format!("'{}' is not declared in the loaded sources", tok.text(&doc.text))}),
                ];
            }
            (id, syms)
        }
    };
    let d = &syms[0];
    let (refs, partial) = find_references(s, &r, id, &syms, true);
    let mut rows = Vec::new();
    let mut head = row_for(
        s,
        d,
        Some(
            signature(&r, d, &Map::default())
                .lines()
                .last()
                .unwrap_or("")
                .to_string(),
        ),
        0,
    );
    head["kind"] = json!("focus");
    head["detail"] = json!(d.decl().kind.label());
    rows.push(head);
    if trail.is_some() {
        rows.push(json!({"kind": "history", "label": "Back", "navigation": {"back": 1}}));
    }
    // Rows only need each file's text and line index, which the index keeps:
    // files the search parsed may have left the parse cache already.
    let writes = refs.iter().filter(|x| x.write).count();
    let mut files = 0;
    let mut body = Vec::new();
    for group in refs.chunk_by(|a, b| a.id == b.id) {
        files += 1;
        if body.len() >= 3000 {
            continue;
        }
        let did = group[0].id;
        let Some(slot) = s.ix.slot(did) else { continue };
        let doc = &slot.doc;
        body.push(json!({"kind": "section", "label": slot.display_name(), "detail": group.len().to_string(), "collapsed": did != id && group.len() > 20}));
        for x in group {
            let kind = if x.decl {
                "focus"
            } else if x.write {
                "write"
            } else {
                "read"
            };
            let line = source_line(doc, x.start);
            let (l, _) = doc.lines.position(&doc.text, x.start);
            let mut v = json!({"label": line.trim(), "kind": kind, "detail": format!("{}", l + 1)});
            if let Some(loc) = s.location(x.id, x.start, x.end) {
                v["location"] = loc;
            }
            if !line.is_empty() {
                v["sourceLine"] = json!(line);
            }
            body.push(v);
        }
    }
    rows.push(json!({"kind": "info", "label": format!("{}{}", plural(refs.len(), "use"), if partial { "+" } else { "" }), "detail": format!("{} · {}", plural(writes, "write"), plural(files, "file"))}));
    rows.extend(body);
    // Looking through every program that includes a library takes longer than
    // a view at the cursor may.
    let name = d.name().trim_start_matches('~').to_string();
    if s.on_demand
        && !matches!(crate::server::key_of(d), crate::server::Key::Local(..))
        && !s.searched.contains_key(&(Look::Everywhere, name))
    {
        rows.push(
            json!({"kind": "info", "label": "Other programs", "detail": "use Find References"}),
        );
    }
    rows
}

// ── Files ──────────────────────────────────────────────────────────────

/// Loaded sources by folder, and the build settings in use.
fn files_view(s: &Server) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut folders: std::collections::BTreeMap<String, Vec<(String, String, usize, bool)>> =
        Default::default();
    for (_, slot) in s.ix.workspace_docs() {
        let key = crate::index::path_key(&slot.uri);
        let (dir, name) = key.rsplit_once('/').unwrap_or(("", key.as_str()));
        folders.entry(dir.to_string()).or_default().push((
            name.to_string(),
            slot.uri.clone(),
            slot.doc.decls.len(),
            slot.open,
        ));
    }
    if folders.is_empty() {
        return vec![json!({"kind": "info", "label": "No C or C++ sources loaded yet"})];
    }
    match s.ix.config.summary() {
        Some(summary) => {
            rows.push(json!({"kind": "section", "label": "Build settings", "detail": summary}));
            for dir in s.ix.config.include_dirs(None).iter().take(200) {
                rows.push(json!({"label": dir, "kind": "module", "detail": "include path"}));
            }
            let mut defines: Vec<String> = s.ix.config.defines(None).into_iter().map(|(k, v)| match v { Some(v) => format!("{k}={v}"), None => format!("-U{k}") }).collect();
            defines.sort();
            if !defines.is_empty() {
                rows.push(json!({"kind": "section", "label": "Defines", "detail": defines.len().to_string(), "collapsed": defines.len() > 12}));
                for d in defines.into_iter().take(500) {
                    rows.push(json!({"label": d, "kind": "code"}));
                }
            }
        }
        None => rows.push(json!({"kind": "info", "label": "No build settings", "detail": "add compile_commands.json or compile_flags.txt"})),
    }
    let total: usize = folders.values().map(Vec::len).sum();
    rows.push(json!({"kind": "section", "label": "Sources", "detail": total.to_string()}));
    let many = folders.len() > 6;
    for (dir, mut files) in folders {
        files.sort();
        rows.push(json!({"kind": "section", "label": if dir.is_empty() { "/".to_string() } else { dir }, "detail": files.len().to_string(), "collapsed": many}));
        for (name, uri, decls, open) in files.into_iter().take(2000) {
            rows.push(json!({"label": name, "kind": "file", "detail": format!("{decls} declarations{}", if open { " · open" } else { "" }),
                "location": {"uri": uri, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}}}));
        }
    }
    rows
}

/// `1 file`, `3 files`.
fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}
