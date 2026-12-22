//! Time one request after indexing a folder: `one <root> <file> <line> <col> [method]`.
use serde_json::json;
use std::time::Instant;
use vtcode_cpp::Server;
use vtcode_extension_api::language::{LanguageServer, Update};
fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out)
        } else if p.extension().is_some_and(|x| {
            matches!(
                x.to_str(),
                Some("h" | "hpp" | "cpp" | "c" | "cc" | "inc" | "def")
            )
        }) {
            out.push(p)
        }
    }
}
fn uri(p: &std::path::Path) -> String {
    format!(
        "file:///{}",
        p.to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches('/')
    )
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut files = Vec::new();
    walk(std::path::Path::new(&a[0]), &mut files);
    let mut s = Server::default();
    for p in &files {
        if let Ok(t) = std::fs::read_to_string(p) {
            s.update(
                Update {
                    uri: uri(p),
                    version: None,
                    range: None,
                    config: false,
                    ..Default::default()
                },
                &t,
            );
        }
    }
    let f = std::path::Path::new(&a[1]);
    let text = std::fs::read_to_string(f).unwrap();
    s.update(
        Update {
            uri: uri(f),
            version: Some(1),
            range: None,
            config: false,
            ..Default::default()
        },
        &text,
    );
    let method = a
        .get(4)
        .cloned()
        .unwrap_or("textDocument/references".into());
    let p = json!({"textDocument": {"uri": uri(f)}, "position": {"line": a[2].parse::<u32>().unwrap(), "character": a[3].parse::<u32>().unwrap()}, "context": {"includeDeclaration": true}, "view": "uses"});
    s.request("textDocument/hover", &p);
    let t = Instant::now();
    let v = s.request(&method, &p);
    println!(
        "{method}: {:?}, {} results",
        t.elapsed(),
        v.as_array().map_or(0, |a| a.len())
    );
}
