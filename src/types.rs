//! Structured types parsed from declaration text. A type remembers where it
//! was written so names resolve in the right scope.
use crate::lex::{self, K, Tok};
use crate::parse::is_type_keyword;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Ty {
    /// Qualified base name without template arguments: `std::vector`, `int`.
    pub name: String,
    pub args: Vec<Ty>,
    /// Template arguments of the qualifier: `X` in `A<X>::B`.
    pub qargs: Vec<Ty>,
    pub ptr: u8,
    pub is_ref: bool,
    pub is_const: bool,
    /// Document and offset whose scope the name is written in.
    pub at: Option<(u32, u32)>,
    /// A function type `R(Args)`; `name` holds the return type text.
    pub func: bool,
    /// Non-type template argument or unparsed text.
    pub value: bool,
}

const BUILTIN_WORDS: &[&str] = &[
    "void", "bool", "char", "wchar_t", "char8_t", "char16_t", "char32_t", "short", "int", "long",
    "float", "double", "signed", "unsigned", "_Bool", "_Complex", "__int8", "__int16", "__int32",
    "__int64", "__int128", "auto",
];

impl Ty {
    pub fn named(name: &str) -> Ty {
        Ty {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn is_unknown(&self) -> bool {
        self.name.is_empty()
    }

    pub fn is_auto(&self) -> bool {
        self.name == "auto" || self.name == "decltype(auto)"
    }

    pub fn is_builtin(&self) -> bool {
        self.name.split(' ').all(|w| BUILTIN_WORDS.contains(&w))
            || matches!(
                self.name.as_str(),
                "size_t"
                    | "ssize_t"
                    | "ptrdiff_t"
                    | "intptr_t"
                    | "uintptr_t"
                    | "int8_t"
                    | "int16_t"
                    | "int32_t"
                    | "int64_t"
                    | "uint8_t"
                    | "uint16_t"
                    | "uint32_t"
                    | "uint64_t"
                    | "nullptr_t"
                    | "std::size_t"
                    | "std::nullptr_t"
            )
    }

    /// The last component of the name.
    pub fn base(&self) -> &str {
        self.name.rsplit("::").next().unwrap_or(&self.name)
    }

    pub fn parse(text: &str) -> Ty {
        let toks: Vec<Tok> = lex::lex(text).toks;
        let mut i = 0;
        let mut t = parse_toks(text, &toks, &mut i);
        if t.name.is_empty() && !text.trim().is_empty() && toks.is_empty() {
            t.value = true;
        }
        t
    }

    pub fn parse_at(text: &str, at: (u32, u32)) -> Ty {
        let mut t = Ty::parse(text);
        t.set_at(at);
        t
    }

    pub fn set_at(&mut self, at: (u32, u32)) {
        if self.at.is_none() {
            self.at = Some(at);
        }
        for a in self.args.iter_mut().chain(self.qargs.iter_mut()) {
            a.set_at(at);
        }
    }

    pub fn display(&self) -> String {
        let mut s = String::new();
        if self.is_const && self.ptr == 0 {
            s.push_str("const ");
        }
        s.push_str(self.name.trim_start_matches("::"));
        if !self.args.is_empty() {
            s.push('<');
            for (i, a) in self.args.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&a.display());
            }
            s.push('>');
        }
        for _ in 0..self.ptr {
            s.push('*');
        }
        if self.is_const && self.ptr > 0 {
            s.push_str(" const");
        }
        if self.is_ref {
            s.push('&');
        }
        s
    }

    /// Replace template parameters.
    pub fn subst(&self, map: &HashMap<String, Ty>) -> Ty {
        if map.is_empty() {
            return self.clone();
        }
        if self.args.is_empty()
            && !self.name.contains("::")
            && let Some(rep) = map.get(&self.name)
        {
            let mut out = rep.clone();
            out.ptr += self.ptr;
            out.is_ref |= self.is_ref;
            out.is_const |= self.is_const;
            return out;
        }
        // `T::value_type` with T bound: keep the qualifier bound.
        let mut out = self.clone();
        if let Some((head, rest)) = self.name.split_once("::")
            && let Some(rep) = map.get(head)
            && rep.ptr == 0
        {
            out.name = format!("{}::{}", rep.name, rest);
            out.at = rep.at;
            out.qargs = rep.args.clone();
            out.args = self.args.iter().map(|a| a.subst(map)).collect();
            return out;
        }
        out.args = self.args.iter().map(|a| a.subst(map)).collect();
        out.qargs = self.qargs.iter().map(|a| a.subst(map)).collect();
        out
    }

    pub fn deref(&self) -> Option<Ty> {
        (self.ptr > 0).then(|| {
            let mut t = self.clone();
            t.ptr -= 1;
            t.is_ref = false;
            t
        })
    }

    pub fn value_type(&self) -> Ty {
        let mut t = self.clone();
        t.is_ref = false;
        t.is_const = false;
        t
    }
}

fn parse_toks(src: &str, toks: &[Tok], i: &mut usize) -> Ty {
    let mut ty = Ty::default();
    let mut words: Vec<&str> = Vec::new();
    let at = |i: usize| toks.get(i).map_or("", |t: &Tok| t.text(src));
    // Leading specifiers and the name.
    loop {
        let s = at(*i);
        match s {
            "const" => {
                ty.is_const = true;
                *i += 1;
            }
            "volatile" | "struct" | "class" | "union" | "enum" | "typename" | "static"
            | "inline" | "constexpr" | "extern" | "mutable" | "register" | "thread_local"
            | "__restrict" | "restrict" => *i += 1,
            "decltype" if at(*i + 1) == "(" => {
                // Keep decltype(...) as an opaque name.
                let start = *i;
                *i += 1;
                let mut depth = 0;
                while *i < toks.len() {
                    match at(*i) {
                        "(" => depth += 1,
                        ")" => {
                            depth -= 1;
                            if depth == 0 {
                                *i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    *i += 1;
                }
                ty.name = lex::spell(src, &toks[start..*i]);
                break;
            }
            _ if is_type_keyword(s) => {
                words.push(s);
                *i += 1;
                // `unsigned` / `long` combine with following words.
                while is_type_keyword(at(*i)) || at(*i) == "const" {
                    if at(*i) == "const" {
                        ty.is_const = true;
                    } else {
                        words.push(at(*i));
                    }
                    *i += 1;
                }
                ty.name = words.join(" ");
                break;
            }
            _ if s == "::" || toks.get(*i).is_some_and(|t| t.kind == K::Ident) => {
                let mut name = String::new();
                loop {
                    if at(*i) == "::" {
                        name.push_str("::");
                        *i += 1;
                    }
                    if at(*i) == "template" {
                        *i += 1;
                    }
                    let Some(t) = toks.get(*i).filter(|t| t.kind == K::Ident) else {
                        break;
                    };
                    name.push_str(t.text(src));
                    *i += 1;
                    if at(*i) == "<" {
                        // Template arguments; only the last component's are kept.
                        *i += 1;
                        let mut args = Vec::new();
                        loop {
                            if at(*i) == ">" {
                                *i += 1;
                                break;
                            }
                            if *i >= toks.len() {
                                break;
                            }
                            let start = *i;
                            let mut a = parse_toks(src, toks, i);
                            // Non-type arguments: skip to the separator.
                            let mut depth = 0i32;
                            while *i < toks.len() {
                                match at(*i) {
                                    "(" | "[" | "{" => depth += 1,
                                    ")" | "]" | "}" => depth -= 1,
                                    "<" if depth == 0 && a.value => depth += 0,
                                    "," | ">" if depth <= 0 => break,
                                    _ => {}
                                }
                                *i += 1;
                                a.value = true;
                            }
                            if a.value || a.name.is_empty() {
                                a = Ty {
                                    name: lex::spell(src, &toks[start..*i]),
                                    value: true,
                                    ..Default::default()
                                };
                            }
                            args.push(a);
                            if at(*i) == "," {
                                *i += 1;
                            }
                        }
                        ty.args = args;
                    }
                    if at(*i) == "::"
                        && toks
                            .get(*i + 1)
                            .is_some_and(|t| t.kind == K::Ident || t.text(src) == "template")
                    {
                        // Arguments of the qualifier: `A<T>::B`.
                        ty.qargs = std::mem::take(&mut ty.args);
                        continue;
                    }
                    break;
                }
                ty.name = name.trim_start_matches("::").to_string();
                break;
            }
            _ => break,
        }
    }
    // Declarator part.
    loop {
        match at(*i) {
            "*" => {
                ty.ptr += 1;
                *i += 1;
            }
            "&" | "&&" => {
                ty.is_ref = true;
                *i += 1;
            }
            "const" | "volatile" | "__restrict" | "restrict" => {
                if at(*i) == "const" && ty.ptr == 0 {
                    ty.is_const = true;
                }
                *i += 1;
            }
            "[" => {
                while *i < toks.len() && at(*i) != "]" {
                    *i += 1;
                }
                *i += 1;
                ty.ptr += 1;
            }
            "(" if matches!(at(*i + 1), "*" | "&" | "^") => {
                // Function pointer: R(*)(Args).
                ty.func = true;
                ty.ptr += 1;
                while *i < toks.len() && !matches!(at(*i), "," | ">") {
                    *i += 1;
                }
                break;
            }
            "(" => {
                ty.func = true;
                let mut depth = 0;
                while *i < toks.len() {
                    match at(*i) {
                        "(" => depth += 1,
                        ")" => {
                            depth -= 1;
                            if depth == 0 {
                                *i += 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                    *i += 1;
                }
            }
            _ => break,
        }
    }
    ty
}

/// Names of a template parameter list text (`class T, int N = 3`).
pub fn template_params(text: &str) -> Vec<(String, Option<String>)> {
    let toks = lex::lex(text).toks;
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for i in 0..=toks.len() {
        let s = toks.get(i).map_or(",", |t| t.text(text));
        match s {
            "<" | "(" | "[" | "{" => depth += 1,
            ">" | ")" | "]" | "}" => depth -= 1,
            "," if depth == 0 => {
                let chunk = &toks[start..i];
                start = i + 1;
                let eq = chunk.iter().position(|t| t.text(text) == "=");
                let head = &chunk[..eq.unwrap_or(chunk.len())];
                let name = head
                    .iter()
                    .rev()
                    .find(|t| {
                        t.kind == K::Ident
                            && !matches!(
                                t.text(text),
                                "class"
                                    | "typename"
                                    | "int"
                                    | "unsigned"
                                    | "bool"
                                    | "auto"
                                    | "size_t"
                                    | "char"
                            )
                    })
                    .map(|t| t.text(text).to_string());
                if let Some(n) = name {
                    let default = eq.map(|e| {
                        let a = chunk.get(e + 1).map_or(0, |t| t.start as usize);
                        let b = chunk.last().map_or(0, |t| t.end as usize);
                        text[a..b].to_string()
                    });
                    out.push((n, default));
                } else {
                    out.push((String::new(), None));
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_types() {
        let t = Ty::parse("const std::map<std::string, std::vector<Foo*>>&");
        assert_eq!(t.name, "std::map");
        assert!(t.is_const && t.is_ref);
        assert_eq!(t.args[1].name, "std::vector");
        assert_eq!(t.args[1].args[0].ptr, 1);
        assert_eq!(Ty::parse("unsigned long long").name, "unsigned long long");
        assert_eq!(Ty::parse("char const* const").ptr, 1);
        assert_eq!(Ty::parse("int[3]").ptr, 1);
        let a = Ty::parse("std::array<int, 3>");
        assert!(a.args[1].value);
        assert_eq!(Ty::parse("typename T::value_type").name, "T::value_type");
        let mut m = HashMap::new();
        m.insert("T".to_string(), Ty::parse("Foo"));
        assert_eq!(Ty::parse("const T&").subst(&m).display(), "const Foo&");
        assert_eq!(
            template_params("class T, class Alloc = allocator<T>")[1]
                .1
                .as_deref(),
            Some("allocator<T>")
        );
        assert_eq!(template_params("typename... Ts")[0].0, "Ts");
    }
}
