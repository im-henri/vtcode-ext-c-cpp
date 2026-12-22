//! Build configuration from compile_commands.json, compile_flags.txt and
//! VS Code's c_cpp_properties.json: include directories and defines.
use crate::fast::HashMap;
use crate::index::path_key;
use serde_json::Value;

#[derive(Default, Clone, Debug)]
pub struct Flags {
    pub includes: Vec<String>,
    pub defines: Vec<(String, Option<String>)>,
    pub std: Option<String>,
}

#[derive(Default, Clone, Debug)]
pub struct Config {
    /// Per configuration file, so files can be replaced independently.
    pub files: HashMap<String, Flags>,
}

impl Config {
    pub fn is_config(uri: &str) -> bool {
        let name = uri.rsplit('/').next().unwrap_or(uri);
        matches!(
            name,
            "compile_commands.json" | "compile_flags.txt" | "c_cpp_properties.json"
        )
    }

    pub fn update(&mut self, uri: &str, text: &str) {
        let name = uri.rsplit('/').next().unwrap_or(uri);
        let base = {
            let key = path_key(uri);
            key.rsplit_once('/')
                .map(|(d, _)| d.to_string())
                .unwrap_or_default()
        };
        let flags = match name {
            "compile_commands.json" => compile_commands(text),
            "compile_flags.txt" => {
                let args: Vec<String> = text
                    .lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect();
                parse_args(&args, &base)
            }
            "c_cpp_properties.json" => cpp_properties(text, &base),
            _ => return,
        };
        self.files.insert(uri.to_string(), flags);
    }

    pub fn remove(&mut self, uri: &str) {
        self.files.remove(uri);
    }

    /// Include folders of all settings files, or of `only` those named.
    pub fn include_dirs(&self, only: Option<&[String]>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut keys: Vec<&String> = self
            .files
            .keys()
            .filter(|k| only.is_none_or(|only| only.contains(k)))
            .collect();
        keys.sort();
        for k in keys {
            for d in &self.files[k].includes {
                if !out.contains(d) {
                    out.push(d.clone());
                }
            }
        }
        out
    }

    pub fn defines(&self, only: Option<&[String]>) -> HashMap<String, Option<String>> {
        let mut out = HashMap::default();
        for (k, f) in &self.files {
            if only.is_some_and(|only| !only.contains(k)) {
                continue;
            }
            for (k, v) in &f.defines {
                out.insert(k.clone(), v.clone());
            }
        }
        out
    }

    pub fn summary(&self) -> Option<String> {
        if self.files.is_empty() {
            return None;
        }
        let mut names: Vec<&str> = self
            .files
            .keys()
            .map(|k| k.rsplit('/').next().unwrap_or(k))
            .collect();
        names.sort();
        names.dedup();
        Some(names.join(", "))
    }
}

/// Split a shell-like command line.
pub fn split_command(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    let mut chars = cmd.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') if matches!(chars.peek(), Some('"') | Some('\\')) => {
                cur.push(chars.next().unwrap());
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                any = true;
            }
            (None, '\\') if matches!(chars.peek(), Some('"') | Some(' ')) => {
                cur.push(chars.next().unwrap());
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            (None, c) => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn absolute(dir: &str, p: &str) -> String {
    let p = p.replace('\\', "/");
    let is_abs = p.starts_with('/') || (p.len() > 2 && p.as_bytes()[1] == b':');
    let joined = if is_abs {
        p
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), p)
    };
    normalize(&joined)
}

/// Resolve `.` and `..` components and lower-case Windows paths.
pub fn normalize(p: &str) -> String {
    let p = p.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    let rooted = p.starts_with('/');
    for part in p.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 || (parts.len() == 1 && !parts[0].ends_with(':')) {
                    parts.pop();
                }
            }
            x => parts.push(x),
        }
    }
    let mut out = parts.join("/");
    if rooted {
        out.insert(0, '/');
    }
    if out.len() > 1 && out.as_bytes()[1] == b':' {
        out = out.to_ascii_lowercase();
    }
    out
}

pub fn parse_args(args: &[String], dir: &str) -> Flags {
    let mut f = Flags::default();
    let mut i = 0;
    let take = |i: &mut usize, flag: &str, a: &str| -> Option<String> {
        if a == flag {
            *i += 1;
            args.get(*i).cloned()
        } else {
            a.strip_prefix(flag).map(str::to_string)
        }
    };
    while i < args.len() {
        let a = args[i].as_str();
        for flag in [
            "-I",
            "/I",
            "-isystem",
            "-iquote",
            "-idirafter",
            "--include-directory=",
        ] {
            if a.starts_with(flag) && !(flag == "-I" && a.starts_with("-include")) {
                if let Some(v) = take(&mut i, flag, a) {
                    let d = absolute(dir, v.trim_start_matches('='));
                    if !f.includes.contains(&d) {
                        f.includes.push(d);
                    }
                }
                break;
            }
        }
        if a.starts_with("-D") || a.starts_with("/D") {
            let flag = &a[..2];
            if let Some(v) = take(&mut i, flag, a) {
                match v.split_once('=') {
                    Some((k, val)) => f.defines.push((k.to_string(), Some(val.to_string()))),
                    None => f.defines.push((v, Some(String::new()))),
                }
            }
        } else if a.starts_with("-U") || a.starts_with("/U") {
            let flag = &a[..2];
            if let Some(v) = take(&mut i, flag, a) {
                f.defines.push((v, None));
            }
        } else if let Some(s) = a.strip_prefix("-std=").or_else(|| a.strip_prefix("/std:")) {
            f.std = Some(s.to_string());
        }
        i += 1;
    }
    f
}

fn compile_commands(text: &str) -> Flags {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(text) else {
        return Flags::default();
    };
    let mut merged = Flags::default();
    let mut counts: HashMap<(String, Option<String>), usize> = HashMap::default();
    // The host sends each distinct set of flags once, with its count.
    let count = |e: &Value| e["count"].as_u64().unwrap_or(1).max(1) as usize;
    let total = entries.iter().map(count).sum::<usize>().max(1);
    for e in entries.iter().take(20_000) {
        let dir = e["directory"].as_str().unwrap_or("").replace('\\', "/");
        let args: Vec<String> = if let Some(a) = e["arguments"].as_array() {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        } else {
            split_command(e["command"].as_str().unwrap_or(""))
        };
        let f = parse_args(&args, &dir);
        for d in f.includes {
            if !merged.includes.contains(&d) {
                merged.includes.push(d);
            }
        }
        for d in f.defines {
            *counts.entry(d).or_default() += count(e);
        }
        if merged.std.is_none() {
            merged.std = f.std;
        }
    }
    // Defines shared by most translation units apply to headers too.
    let mut defs: Vec<_> = counts
        .into_iter()
        .filter(|(_, n)| *n * 2 >= total)
        .map(|(d, _)| d)
        .collect();
    defs.sort();
    merged.defines = defs;
    merged
}

fn cpp_properties(text: &str, base: &str) -> Flags {
    let mut f = Flags::default();
    let Ok(v) = serde_json::from_str::<Value>(&strip_json_comments(text)) else {
        return f;
    };
    // `.vscode/c_cpp_properties.json`: the workspace is the parent folder.
    let root = base.strip_suffix("/.vscode").unwrap_or(base);
    let Some(configs) = v["configurations"].as_array() else {
        return f;
    };
    // Prefer the configuration for this platform, else the first.
    let config = configs
        .iter()
        .find(|c| {
            c["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case("win32"))
        })
        .or_else(|| configs.first());
    let Some(c) = config else { return f };
    for p in c["includePath"].as_array().into_iter().flatten() {
        let Some(p) = p.as_str() else { continue };
        let p = p
            .replace("${workspaceFolder}", root)
            .replace("${workspaceRoot}", root);
        let p = p.trim_end_matches("/**").trim_end_matches("\\**");
        if p.contains("${") {
            continue;
        }
        let d = absolute(root, p);
        if !f.includes.contains(&d) {
            f.includes.push(d);
        }
    }
    for d in c["defines"].as_array().into_iter().flatten() {
        if let Some(d) = d.as_str() {
            match d.split_once('=') {
                Some((k, v)) => f.defines.push((k.into(), Some(v.into()))),
                None => f.defines.push((d.into(), Some(String::new()))),
            }
        }
    }
    f.std = c["cppStandard"].as_str().map(str::to_string);
    f
}

fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let b = text.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            out.push(c as char);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1] as char);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        out.push(c as char);
        i += 1;
    }
    // Keep non-ASCII intact.
    if text.is_ascii() {
        out
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_compile_commands_and_flags() {
        let cc = r#"[{"directory":"C:/proj/build","command":"cl.exe /IC:\\proj\\include -I../src -DFOO=1 /DBAR -std=c++20 -c ../src/a.cpp","file":"../src/a.cpp"},
                     {"directory":"C:/proj/build","arguments":["g++","-I","../src","-DFOO=1","-c","b.cpp"],"file":"b.cpp"}]"#;
        let f = compile_commands(cc);
        assert!(f.includes.contains(&"c:/proj/include".to_string()), "{f:?}");
        assert!(f.includes.contains(&"c:/proj/src".to_string()));
        assert!(f.defines.contains(&("FOO".into(), Some("1".into()))));
        assert_eq!(split_command("a \"b c\" d\\ e"), vec!["a", "b c", "d e"]);
        let p = cpp_properties(
            r#"{ // c
          "configurations":[{"name":"Win32","includePath":["${workspaceFolder}/**","${workspaceFolder}/lib/inc"],"defines":["X=2","Y"]}]}"#,
            "c:/w/.vscode",
        );
        assert_eq!(
            p.includes,
            vec!["c:/w".to_string(), "c:/w/lib/inc".to_string()]
        );
        assert_eq!(p.defines.len(), 2);
    }
}
