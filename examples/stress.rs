//! Parse every C/C++ file below the given folders and report crashes, slow
//! files and diagnostics that suggest the parser misread real code.
//! `cargo run --release --example stress -- DIR...`
use std::{path::Path, time::Instant};
use vtcode_cpp::parse::{Doc, is_cpp_path};

const EXT: &[&str] = &[
    "c", "h", "cpp", "cc", "cxx", "hpp", "hh", "hxx", "inl", "ipp", "tcc", "C", "H",
];

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            walk(&p, out);
        } else if ft.is_file()
            && p.extension()
                .and_then(|x| x.to_str())
                .is_some_and(|x| EXT.contains(&x))
            || (ft.is_file()
                && p.extension().is_none()
                && p.parent()
                    .is_some_and(|d| d.ends_with("include") || d.to_string_lossy().contains("c++")))
        {
            out.push(p);
        }
    }
}

fn main() {
    let mut files = Vec::new();
    for d in std::env::args().skip(1) {
        walk(Path::new(&d), &mut files);
    }
    let mut total_bytes = 0usize;
    let mut total_decls = 0usize;
    let mut slow = Vec::new();
    let mut bad = Vec::new();
    let mut panics = 0;
    let mut suspicious = 0usize;
    let mut samples: Vec<String> = Vec::new();
    let started = Instant::now();
    let mut codes: std::collections::BTreeMap<String, usize> = Default::default();
    for f in &files {
        let Ok(bytes) = std::fs::read(f) else {
            continue;
        };
        if bytes.len() > 8 << 20 {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        total_bytes += text.len();
        let cpp = is_cpp_path(&f.to_string_lossy()).unwrap_or(true);
        let t = Instant::now();
        let res = std::panic::catch_unwind(|| Doc::parse(text, cpp, &Default::default(), true));
        let el = t.elapsed();
        match res {
            Ok(doc) => {
                total_decls += doc.decls.len();
                for d in &doc.decls {
                    let name = doc.name(d);
                    let ty = &*d.ty;
                    let opens = ty.matches('<').count();
                    let closes = ty.matches('>').count() - ty.matches("->").count();
                    let bad_ty = !d.kind.is_record()
                        && d.kind != vtcode_cpp::parse::Kind::Enum
                        && (opens != closes
                            || ty.starts_with(['>', ',', ')', ']', '}', '=', ';'])
                            || ty.contains(';'));
                    let bad_name = vtcode_cpp::parse::is_keyword(name, doc.cpp)
                        && !name.starts_with("operator");
                    let skip = d.has(vtcode_cpp::parse::flag::ANON)
                        || d.kind == vtcode_cpp::parse::Kind::Macro
                        || ty.contains('?')
                        || ty.contains("sizeof")
                        || ty.contains("<=")
                        || ty.contains(">=");
                    if (bad_ty || bad_name) && !skip {
                        suspicious += 1;
                        if samples.len() < 40 {
                            let (l, _) = doc.lines.position(&doc.text, d.name.0);
                            samples.push(format!(
                                "{}:{} {} {name} : {ty}",
                                f.display(),
                                l + 1,
                                d.kind.label()
                            ));
                        }
                    }
                }
                slow.push((el, f.clone(), doc.text.len()));
                let unbalanced: Vec<_> = doc
                    .diags
                    .iter()
                    .filter(|d| d.code == "unbalanced" || d.code == "missing-semicolon")
                    .collect();
                for d in &doc.diags {
                    *codes
                        .entry(format!(
                            "{}: {}",
                            d.code,
                            d.msg.split('\'').next().unwrap_or("")
                        ))
                        .or_default() += 1;
                }
                if !unbalanced.is_empty() {
                    let d = unbalanced[0];
                    let (l, c) = doc.lines.position(&doc.text, d.start);
                    bad.push(format!(
                        "{}:{}:{} {} (+{})",
                        f.display(),
                        l + 1,
                        c + 1,
                        d.msg,
                        unbalanced.len() - 1
                    ));
                }
            }
            Err(_) => {
                panics += 1;
                println!("PANIC {}", f.display());
            }
        }
    }
    slow.sort_by_key(|s| std::cmp::Reverse(s.0));
    println!(
        "{} files, {:.1} MiB, {} decls, {} panics, {:.2?} total ({:.1} MiB/s)",
        files.len(),
        total_bytes as f64 / 1048576.0,
        total_decls,
        panics,
        started.elapsed(),
        total_bytes as f64 / 1048576.0 / started.elapsed().as_secs_f64()
    );
    println!("slowest:");
    for (el, f, len) in slow.iter().take(5) {
        println!("  {el:.2?} {} ({} KiB)", f.display(), len / 1024);
    }
    println!("diagnostics:");
    for (k, v) in &codes {
        println!("  {v:>6} {k}");
    }
    println!("suspicious declarations: {suspicious}");
    for s in &samples {
        println!("  {s}");
    }
    println!("files with structural diagnostics: {}", bad.len());
    for b in bad.iter().take(40) {
        println!("  {b}");
    }
}
