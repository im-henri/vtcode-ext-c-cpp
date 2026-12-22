//! Drive the language server over a real project the way VTCode does:
//! index the workspace, open files, then send every request kind at many
//! positions. Reports panics, slow requests and empty results.
//!
//! `cargo run --release --example serve -- <root> [file-to-open ...]`
//! Without files, opens up to 12 of the largest sources.
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vtcode_cpp::Server;
use vtcode_extension_api::language::{LanguageServer, Update};

const EXTS: &[&str] = &[
    "c", "cc", "cpp", "cxx", "c++", "h", "hh", "hpp", "hxx", "h++", "inl", "ipp", "tpp", "tcc",
];

fn skipped(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "target" | "node_modules" | "__pycache__" | "venv" | "dist" | "build"
        )
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !skipped(&name) {
                walk(&p, out);
            }
        } else if name == "compile_commands.json"
            || name == "compile_flags.txt"
            || p.extension()
                .is_some_and(|x| EXTS.contains(&x.to_string_lossy().as_ref()))
        {
            out.push(p);
        }
    }
}

fn uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    format!("file:///{}", s.trim_start_matches('/')).replace(' ', "%20")
}

struct Stats {
    calls: usize,
    total: Duration,
    worst: Vec<(Duration, String)>,
    panics: Vec<String>,
    nonempty: usize,
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(args.first().expect("root"));
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    // The host's limits.
    let mut total = 0usize;
    files.retain(|p| {
        let len = std::fs::metadata(p).map(|m| m.len() as usize).unwrap_or(0);
        if len > 8 << 20 || total + len > 32 << 20 {
            return false;
        }
        total += len;
        true
    });
    files.truncate(8192);
    let mut s = Server::default();
    let t0 = Instant::now();
    let mut worst_update = (Duration::ZERO, String::new());
    for p in &files {
        let Ok(text) = std::fs::read_to_string(p) else {
            continue;
        };
        let t = Instant::now();
        s.update(
            Update {
                uri: uri(p),
                version: None,
                range: None,
                config: false,
                ..Default::default()
            },
            &text,
        );
        let e = t.elapsed();
        if std::env::var("SERVE_TRACE").is_ok() && e > Duration::from_millis(5) {
            println!("  update {:.1?} {} ({} bytes)", e, p.display(), text.len());
        }
        if e > worst_update.0 {
            worst_update = (e, p.display().to_string());
        }
    }
    println!(
        "indexed {} files, {:.1} MiB in {:.2?} (slowest {:.2?} {})",
        files.len(),
        total as f64 / (1 << 20) as f64,
        t0.elapsed(),
        worst_update.0,
        worst_update.1
    );
    let mut open: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
    if open.is_empty() {
        let mut by_size: Vec<&PathBuf> = files
            .iter()
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    matches!(
                        x.to_string_lossy().as_ref(),
                        "c" | "cc" | "cpp" | "cxx" | "h" | "hpp"
                    )
                })
            })
            .collect();
        by_size
            .sort_by_key(|p| std::cmp::Reverse(std::fs::metadata(p).map(|m| m.len()).unwrap_or(0)));
        // A mix: the largest and some mid-sized ones.
        let n = by_size.len();
        for (i, p) in by_size.iter().enumerate() {
            if i < 4 || (i % (n / 8).max(1) == 0 && open.len() < 12) {
                open.push((*p).clone());
            }
        }
    }
    let mut stats: std::collections::BTreeMap<&'static str, Stats> = Default::default();
    let budget_per_file = std::env::var("SERVE_POSITIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(150usize);
    for p in &open {
        let Ok(text) = std::fs::read_to_string(p) else {
            continue;
        };
        let u = uri(p);
        s.update(
            Update {
                uri: u.clone(),
                version: Some(1),
                range: None,
                config: false,
                ..Default::default()
            },
            &text,
        );
        let doc_methods: &[&'static str] = &[
            "textDocument/semanticTokens/full",
            "textDocument/documentSymbol",
            "textDocument/foldingRange",
            "textDocument/documentLink",
            "textDocument/diagnostic",
            "textDocument/inlayHint",
        ];
        for m in doc_methods {
            let params = json!({"textDocument": {"uri": u}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 200, "character": 0}}, "view": "outline"});
            run(&mut s, &mut stats, m, &params, p);
        }
        run(
            &mut s,
            &mut stats,
            "vtcode/sidebar",
            &json!({"textDocument": {"uri": u}, "view": "outline"}),
            p,
        );
        run(
            &mut s,
            &mut stats,
            "vtcode/sidebar",
            &json!({"textDocument": {"uri": u}, "view": "includes"}),
            p,
        );
        // Positions: identifiers spread over the file, plus after `.`/`->`/`::`.
        let mut positions = Vec::new();
        let bytes = text.as_bytes();
        let mut line = 0u32;
        let mut col = 0u32;
        let mut i = 0;
        let mut ident_starts = Vec::new();
        while i < bytes.len() {
            let c = bytes[i];
            if c == b'\n' {
                line += 1;
                col = 0;
                i += 1;
                continue;
            }
            let word_start = (c.is_ascii_alphabetic() || c == b'_')
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'));
            if word_start {
                ident_starts.push((line, col + 1, i));
            }
            if text.is_char_boundary(i) {
                let ch = text[i..].chars().next().unwrap();
                col += ch.len_utf16() as u32;
                i += ch.len_utf8();
            } else {
                i += 1;
            }
        }
        let step = (ident_starts.len() / budget_per_file).max(1);
        for (k, &(l, c, _)) in ident_starts.iter().enumerate() {
            if k % step == 0 {
                positions.push((l, c));
            }
        }
        let methods: &[&'static str] = &[
            "textDocument/hover",
            "textDocument/definition",
            "textDocument/declaration",
            "textDocument/typeDefinition",
            "textDocument/documentHighlight",
            "textDocument/completion",
            "textDocument/signatureHelp",
            "textDocument/prepareRename",
            "textDocument/codeAction",
            "textDocument/selectionRange",
            "vtcode/inspect:class",
            "vtcode/inspect:uses",
        ];
        for (k, (l, c)) in positions.iter().enumerate() {
            let pos = json!({"line": l, "character": c});
            for m in methods {
                let (method, view) = m.split_once(':').unwrap_or((m, ""));
                let params = json!({"textDocument": {"uri": u}, "position": pos, "positions": [pos], "view": view,
                    "range": {"start": pos, "end": pos}, "context": {"diagnostics": [], "includeDeclaration": true}});
                run(&mut s, &mut stats, method, &params, p);
            }
            // Expensive ones on a subset.
            if k % 10 == 0 {
                let params = json!({"textDocument": {"uri": u}, "position": pos, "context": {"includeDeclaration": true}, "view": "calls"});
                run(&mut s, &mut stats, "textDocument/references", &params, p);
                run(
                    &mut s,
                    &mut stats,
                    "textDocument/implementation",
                    &params,
                    p,
                );
                run(&mut s, &mut stats, "vtcode/inspect", &params, p);
                let prep = run(
                    &mut s,
                    &mut stats,
                    "textDocument/prepareCallHierarchy",
                    &params,
                    p,
                );
                if let Some(item) = prep.as_array().and_then(|a| a.first()) {
                    run(
                        &mut s,
                        &mut stats,
                        "callHierarchy/incomingCalls",
                        &json!({"item": item}),
                        p,
                    );
                    run(
                        &mut s,
                        &mut stats,
                        "callHierarchy/outgoingCalls",
                        &json!({"item": item}),
                        p,
                    );
                }
            }
        }
        // Typing: insert `.` after an identifier mid-file and complete.
        for (k, &(l, c, at)) in ident_starts.iter().enumerate().step_by(step * 7 + 1) {
            let end = text[at..]
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .map_or(text.len(), |e| at + e);
            let edited = format!("{}.{}", &text[..end], &text[end..]);
            s.update(
                Update {
                    uri: u.clone(),
                    version: Some(2 + k as i32),
                    range: Some([end, end]),
                    config: false,
                    ..Default::default()
                },
                ".",
            );
            let word = (end - at) as u32;
            let pos = json!({"line": l, "character": c - 1 + word + 1});
            run(
                &mut s,
                &mut stats,
                "textDocument/completion",
                &json!({"textDocument": {"uri": u}, "position": pos}),
                p,
            );
            s.update(
                Update {
                    uri: u.clone(),
                    version: Some(1000 + k as i32),
                    range: Some([end, end + 1]),
                    config: false,
                    ..Default::default()
                },
                "",
            );
            let _ = edited;
        }
        run(
            &mut s,
            &mut stats,
            "workspace/symbol",
            &json!({"query": "get"}),
            p,
        );
    }
    println!(
        "{:<36} {:>7} {:>10} {:>9} {:>9}  slowest",
        "method", "calls", "total", "avg", "nonempty"
    );
    for (m, st) in &stats {
        let avg = st.total / st.calls.max(1) as u32;
        let slow = st
            .worst
            .last()
            .map(|w| format!("{:.1?} {}", w.0, w.1))
            .unwrap_or_default();
        println!(
            "{m:<36} {:>7} {:>10.1?} {:>9.1?} {:>8}%  {slow}",
            st.calls,
            st.total,
            avg,
            st.nonempty * 100 / st.calls.max(1)
        );
    }
    let panics: Vec<&String> = stats.values().flat_map(|s| s.panics.iter()).collect();
    println!("panics: {}", panics.len());
    for p in panics.iter().take(20) {
        println!("  {p}");
    }
}

fn run(
    s: &mut Server,
    stats: &mut std::collections::BTreeMap<&'static str, Stats>,
    method: &str,
    params: &Value,
    file: &Path,
) -> Value {
    let key: &'static str = Box::leak(
        format!(
            "{method}{}",
            params["view"]
                .as_str()
                .filter(|v| method.starts_with("vtcode") && !v.is_empty())
                .map(|v| format!(":{v}"))
                .unwrap_or_default()
        )
        .into_boxed_str(),
    );
    let t = Instant::now();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.request(method, params)));
    let e = t.elapsed();
    let st = stats.entry(key).or_insert(Stats {
        calls: 0,
        total: Duration::ZERO,
        worst: Vec::new(),
        panics: Vec::new(),
        nonempty: 0,
    });
    st.calls += 1;
    st.total += e;
    let where_ = format!(
        "{}:{}:{}",
        file.file_name().unwrap().to_string_lossy(),
        params["position"]["line"]
            .as_u64()
            .map(|l| l + 1)
            .unwrap_or(0),
        params["position"]["character"]
    );
    if st.worst.last().is_none_or(|w| e > w.0) {
        st.worst.push((e, where_.clone()));
    }
    match r {
        Ok(v) => {
            let nonempty = match &v {
                Value::Null => false,
                Value::Array(a) => !a.is_empty(),
                Value::Object(o) => o
                    .get("items")
                    .is_none_or(|i| i.as_array().is_none_or(|a| !a.is_empty())),
                _ => true,
            };
            if nonempty {
                st.nonempty += 1;
            }
            v
        }
        Err(_) => {
            st.panics.push(format!("{method} at {where_}"));
            Value::Null
        }
    }
}
