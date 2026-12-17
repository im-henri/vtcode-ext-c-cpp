//! Print the declarations the parser finds in a file.
//! `cargo run --release --example dump -- path/to/file.cpp`
use vtcode_cpp::parse::{Doc, is_cpp_path};

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let text = std::fs::read_to_string(&path).expect("read");
    let cpp = is_cpp_path(&path).unwrap_or(true);
    let doc = Doc::parse(text, cpp, &Default::default(), true);
    for (i, d) in doc.decls.iter().enumerate() {
        let (line, _) = doc.lines.position(&doc.text, d.name.0);
        let depth = {
            let mut n = 0;
            let mut s = d.scope;
            while s != u32::MAX {
                n += 1;
                s = doc.scopes[s as usize].parent;
            }
            n - 1
        };
        println!(
            "{:>4} {:indent$}{:<12} {} : {} {} [{}] {}{}",
            line + 1,
            "",
            d.kind.label(),
            doc.name(d),
            d.ty,
            d.sig,
            doc.decl_container(d),
            if d.qual.is_empty() {
                String::new()
            } else {
                format!("qual={} ", d.qual)
            },
            if d.init.1 > d.init.0 {
                format!(
                    "= {}",
                    doc.slice(d.init).chars().take(30).collect::<String>()
                )
            } else {
                String::new()
            },
            indent = depth * 2
        );
        let _ = i;
    }
    for d in &doc.diags {
        let (l, c) = doc.lines.position(&doc.text, d.start);
        println!("DIAG {}:{} {}", l + 1, c + 1, d.msg);
    }
}
