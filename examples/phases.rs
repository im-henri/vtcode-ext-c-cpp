//! Time the parse phases of one file: `cargo run --release --example phases -- FILE`
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("file");
    let text = std::fs::read_to_string(&path).expect("read");
    let t = Instant::now();
    let lexed = vtcode_cpp::lex::lex(&text);
    println!("lex {:?} ({} tokens)", t.elapsed(), lexed.toks.len());
    let t = Instant::now();
    let env = vtcode_cpp::pp::Env {
        cpp: true,
        ..Default::default()
    };
    let pre = vtcode_cpp::pp::analyze(&text, &lexed, &env);
    println!("pp {:?} ({} groups)", t.elapsed(), pre.groups.len());
    for full in [false, true] {
        let t = Instant::now();
        let doc = vtcode_cpp::parse::Doc::parse(text.clone(), true, &env, full);
        println!(
            "parse full={full} {:?} ({} decls, {} scopes)",
            t.elapsed(),
            doc.decls.len(),
            doc.scopes.len()
        );
    }
}
