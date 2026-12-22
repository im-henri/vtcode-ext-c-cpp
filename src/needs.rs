//! What an answer needs beyond the loaded sources. The host loads open files
//! and what they include. Definitions, uses and derived classes elsewhere are
//! searched for by name, and only when the answer cannot be found without:
//! locals, loaded definitions and file-local functions never cause a search.
use crate::features::is_definition;
use crate::parse::{Kind, flag};
use crate::resolve::D;
use crate::server::{Key, Server, Target, key_of};
use serde_json::Value;
use vtcode_extension_api::language::Look;

pub fn needs(s: &Server, method: &str, params: &Value) -> Option<(Look, Vec<String>)> {
    let (look, words) = wanted(s, method, params)?;
    let words: Vec<String> = words
        .into_iter()
        .filter(|word| !word.is_empty() && !searched(s, method, look, word))
        .collect();
    (!words.is_empty()).then_some((look, words))
}

fn searched(s: &Server, method: &str, look: Look, word: &str) -> bool {
    let done = |look| s.searched.get(&(look, word.to_string())).copied();
    match look {
        // A second try can finish: the host has the files in memory by now.
        Look::Everywhere if method == "textDocument/rename" => done(look) == Some(false),
        // Every use includes the definition.
        Look::Definitions => [look, Look::Uses, Look::Everywhere]
            .into_iter()
            .any(|look| done(look).is_some()),
        Look::Uses => done(look).or(done(Look::Everywhere)).is_some(),
        _ => done(look).is_some(),
    }
}

fn wanted(s: &Server, method: &str, params: &Value) -> Option<(Look, Vec<String>)> {
    match method {
        "textDocument/definition"
        | "textDocument/declaration"
        | "textDocument/typeDefinition"
        | "textDocument/prepareCallHierarchy" => definitions(s, method, params),
        "textDocument/references" | "textDocument/rename" => {
            let (_, syms) = under_cursor(s, params)?;
            everywhere(uses(s, syms.first()?))
        }
        "textDocument/implementation" => {
            let (_, syms) = under_cursor(s, params)?;
            let d = syms.first()?;
            if d.kind().is_record() {
                everywhere(derived(s, d))
            } else {
                // Overrides name the class they derive from.
                let class = d.container();
                let class = class.rsplit("::").next().unwrap_or("");
                Some((Look::Everywhere, vec![class.to_string(), base_name(d)]))
            }
        }
        "callHierarchy/incomingCalls" | "typeHierarchy/subtypes" => {
            let name = params["item"]["name"].as_str()?;
            Some((
                Look::Everywhere,
                vec![name.trim_start_matches('~').to_string()],
            ))
        }
        "callHierarchy/outgoingCalls" => None,
        "workspace/symbol" => {
            let query = params["query"].as_str()?.trim();
            (query.chars().count() >= 3).then(|| (Look::Text, vec![query.to_string()]))
        }
        "textDocument/codeAction" => {
            let ((line, character), _) = crate::text::range_of(&params["range"])?;
            let at = serde_json::json!({
                "textDocument": params["textDocument"],
                "position": {"line": line, "character": character},
            });
            // Which header declares a name nothing here knows, and whether a
            // declared function is defined somewhere.
            let (word, syms) = under_cursor(s, &at)?;
            let known = syms
                .first()
                .is_some_and(|d| !d.kind().is_function() || d.decl().has(flag::DEF));
            (!known && !quiet(&word)).then(|| (Look::Definitions, vec![word]))
        }
        "textDocument/completion" => {
            // Typing a path after `#include`.
            let (_, doc, off) = s.at(params)?;
            let line = doc.lines.text(&doc.text, doc.lines.line_of(off));
            let directive = line.trim_start().strip_prefix('#')?.trim_start();
            directive
                .starts_with("in")
                .then(|| (Look::Headers, vec!["*".to_string()]))
        }
        "vtcode/sidebar" if params["view"] == "includes" => {
            let uri = params["textDocument"]["uri"].as_str()?;
            let slot = s.ix.slot(s.ix.id(uri)?)?;
            Some((Look::Includes, vec![slot.display_name()]))
        }
        "vtcode/inspect" => {
            let r = s.r();
            match params["view"].as_str()? {
                "class" => derived(s, &crate::views::class_at(s, &r, params)?),
                "calls" => uses(s, &crate::views::function_at(s, &r, params)?),
                "uses" => uses(s, crate::views::symbols_at(s, &r, params).first()?),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Explicit requests also look at the programs that use a library.
fn everywhere(found: Option<(Look, Vec<String>)>) -> Option<(Look, Vec<String>)> {
    found.map(|(_, words)| (Look::Everywhere, words))
}

fn base_name(d: &D) -> String {
    d.name().trim_start_matches('~').to_string()
}

/// The word under the cursor and what it resolves to.
fn under_cursor(s: &Server, params: &Value) -> Option<(String, Vec<D>)> {
    let (id, doc, off) = s.at(params)?;
    match s.target(id, &doc, off) {
        Target::Syms(tok, syms) => Some((tok.text(&doc.text).to_string(), syms)),
        _ => None,
    }
}

/// Words that are never declared in a source.
fn quiet(word: &str) -> bool {
    word.len() < 2
        || crate::parse::is_keyword(word, true)
        || crate::parse::is_keyword(word, false)
        || word.starts_with("__")
}

fn is_builtin(s: &Server, d: &D) -> bool {
    s.ix.slot(d.id).is_some_and(|slot| slot.builtin.is_some())
}

fn definitions(s: &Server, method: &str, params: &Value) -> Option<(Look, Vec<String>)> {
    let (word, syms) = under_cursor(s, params)?;
    if syms.is_empty() {
        return (!quiet(&word)).then(|| (Look::Definitions, vec![word]));
    }
    if method == "textDocument/declaration"
        || syms
            .iter()
            .any(|d| matches!(key_of(d), Key::Local(..)) || is_builtin(s, d))
    {
        return None;
    }
    let r = s.r();
    let first = syms.first()?;
    if method == "textDocument/typeDefinition" && !first.kind().is_type() {
        // The variable is known; its type may only be declared.
        let mut t = r.type_of(first, &Default::default());
        while t.ptr > 0 {
            t = t.deref()?;
        }
        let full = t.name.trim_start_matches("::");
        let name = full.rsplit("::").next().unwrap_or(full).to_string();
        let known = r
            .record(full)
            .is_some_and(|rec| !rec.decl().has(flag::FORWARD));
        return (!known && !t.is_builtin() && !quiet(&name))
            .then(|| (Look::Definitions, vec![name]));
    }
    if first
        .decl()
        .has(flag::PURE | flag::DELETED | flag::DEFAULTED)
    {
        return None;
    }
    // Overloads can be defined in different files: the one meant must be.
    let sig = crate::features::normalize_sig(&first.decl().sig);
    let defined = s.group(&r, first).iter().any(|d| {
        is_definition(d)
            && (!first.kind().is_function() || crate::features::normalize_sig(&d.decl().sig) == sig)
    });
    (!defined).then(|| (Look::Definitions, vec![base_name(first)]))
}

/// Files with uses of a symbol, unless they can only be in its own file.
fn uses(s: &Server, d: &D) -> Option<(Look, Vec<String>)> {
    if matches!(key_of(d), Key::Local(..)) || is_builtin(s, d) {
        return None;
    }
    let source = s.ix.slot(d.id).is_some_and(|slot| {
        slot.key
            .rsplit('.')
            .next()
            .is_some_and(|e| matches!(e, "c" | "cpp" | "cc" | "cxx" | "c++" | "C" | "CPP"))
    });
    let own = source
        && (d.decl().has(flag::STATIC) && d.container().is_empty() || d.kind() == Kind::Macro);
    (!own).then(|| (Look::Uses, vec![base_name(d)]))
}

fn derived(s: &Server, d: &D) -> Option<(Look, Vec<String>)> {
    // Only C++ classes have derived ones.
    (d.doc.cpp && !is_builtin(s, d) && !matches!(key_of(d), Key::Local(..)))
        .then(|| (Look::Uses, vec![base_name(d)]))
}
