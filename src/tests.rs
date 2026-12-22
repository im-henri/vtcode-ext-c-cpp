//! End-to-end tests through the language server interface.
use crate::Server;
use serde_json::{Value, json};
use vtcode_extension_api::language::{LanguageServer, Update};

struct T {
    s: Server,
    texts: std::collections::HashMap<String, String>,
}

const ROOT: &str = "file:///c:/proj/";

impl T {
    fn new() -> Self {
        T {
            s: Server::default(),
            texts: Default::default(),
        }
    }
    fn uri(name: &str) -> String {
        format!("{ROOT}{name}")
    }
    fn file(&mut self, name: &str, text: &str) -> &mut Self {
        let uri = Self::uri(name);
        self.s.update(
            Update {
                uri: uri.clone(),
                version: None,
                range: None,
                config: false,
                ..Default::default()
            },
            text,
        );
        self.texts.insert(uri, text.to_string());
        self
    }
    fn open(&mut self, name: &str, text: &str) -> &mut Self {
        let uri = Self::uri(name);
        self.s.update(
            Update {
                uri: uri.clone(),
                version: Some(1),
                range: None,
                config: false,
                ..Default::default()
            },
            text,
        );
        self.texts.insert(uri, text.to_string());
        self
    }
    /// Position of `|` inside `needle`, which occurs in the file without it.
    fn pos(&self, name: &str, needle: &str) -> Value {
        let text = &self.texts[&Self::uri(name)];
        let bar = needle.find('|').expect("marker");
        let plain = needle.replace('|', "");
        let at = text
            .find(&plain)
            .unwrap_or_else(|| panic!("{plain} not in {name}"))
            + bar;
        let line = text[..at].matches('\n').count();
        let col = at - text[..at].rfind('\n').map_or(0, |i| i + 1);
        json!({"line": line, "character": col})
    }
    fn req(&mut self, method: &str, params: Value) -> Value {
        self.s.request(method, &params)
    }
    fn at(&mut self, method: &str, name: &str, needle: &str) -> Value {
        let p =
            json!({"textDocument": {"uri": Self::uri(name)}, "position": self.pos(name, needle)});
        self.req(method, p)
    }
    fn hover(&mut self, name: &str, needle: &str) -> String {
        self.at("textDocument/hover", name, needle)["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }
    fn labels(&mut self, name: &str, needle: &str) -> Vec<String> {
        let v = self.at("textDocument/completion", name, needle);
        v["items"]
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .map(|i| i["label"].as_str().unwrap_or("").to_string())
            .collect()
    }
    fn diags(&mut self, name: &str) -> Vec<String> {
        let v = self.req(
            "textDocument/diagnostic",
            json!({"textDocument": {"uri": Self::uri(name)}}),
        );
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["message"].as_str().unwrap().to_string())
            .collect()
    }
    fn def_line(&mut self, name: &str, needle: &str) -> Vec<(String, u64)> {
        let v = self.at("textDocument/definition", name, needle);
        v.as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .map(|l| {
                (
                    l["uri"]
                        .as_str()
                        .unwrap()
                        .rsplit('/')
                        .next()
                        .unwrap()
                        .to_string(),
                    l["range"]["start"]["line"].as_u64().unwrap(),
                )
            })
            .collect()
    }
}

const SHAPES_H: &str = r#"#pragma once
#include <string>
#include <vector>
#include <memory>

namespace geo {

/// A point in the plane.
struct Point {
    double x = 0;
    double y = 0;
    /// Distance from the origin.
    double length() const;
    Point operator+(const Point& o) const;
};

class Shape {
public:
    virtual ~Shape() = default;
    virtual double area() const = 0;
    const std::string& name() const { return name_; }
protected:
    std::string name_;
};

class Circle : public Shape {
public:
    explicit Circle(Point c, double r);
    double area() const override;
    Point center;
    double radius;
};

using PointList = std::vector<Point>;

enum class Color { Red, Green = 4, Blue };

int count(const PointList& pts);

} // namespace geo
"#;

const SHAPES_CPP: &str = r#"#include "shapes.h"
#include <cmath>

namespace geo {

double Point::length() const {
    return std::sqrt(x * x + y * y);
}

Point Point::operator+(const Point& o) const { return Point{x + o.x, y + o.y}; }

Circle::Circle(Point c, double r) : center(c), radius(r) {
    name_ = "circle";
}

double Circle::area() const { return 3.14159 * radius * radius; }

int count(const PointList& pts) { return static_cast<int>(pts.size()); }

}
"#;

const MAIN_CPP: &str = r#"#include "shapes.h"
#include <map>
#include <iostream>

#define SQUARE(x) ((x) * (x))
#define DEBUG_LEVEL 2

#if DEBUG_LEVEL > 3
static int verbose_only = 1;
#endif

int main(int argc, char** argv) {
    geo::Point p{1, 2};
    auto q = p + p;
    geo::PointList pts;
    pts.push_back(p);
    auto first = pts[0];
    for (const auto& pt : pts) {
        std::cout << pt.x;
    }
    std::map<std::string, geo::Point> named;
    for (auto& [key, value] : named) {
        value.y = key.size();
    }
    auto circle = std::make_unique<geo::Circle>(p, 2.0);
    double a = circle->area();
    geo::Shape* shape = circle.get();
    double s = SQUARE(a);
    int n = geo::count(pts);
    geo::Color c = geo::Color::Green;
    return n + static_cast<int>(s + shape->area() + q.length() + first.x);
}
"#;

fn project() -> T {
    let mut t = T::new();
    t.file("shapes.h", SHAPES_H)
        .file("shapes.cpp", SHAPES_CPP)
        .open("main.cpp", MAIN_CPP);
    t
}

#[test]
fn hover_shows_deduced_and_documented_types() {
    let mut t = project();
    let h = t.hover("main.cpp", "auto |q = p + p;");
    assert!(h.contains("geo::Point q"), "{h}");
    let h = t.hover("main.cpp", "auto |first = pts[0];");
    assert!(h.contains("geo::Point first"), "{h}");
    let h = t.hover("main.cpp", "for (const auto& |pt : pts)");
    assert!(h.contains("geo::Point"), "{h}");
    let h = t.hover("main.cpp", "auto& [|key, value]");
    assert!(h.contains("std::string") || h.contains("string key"), "{h}");
    let h = t.hover("main.cpp", "auto& [key, |value]");
    assert!(h.contains("geo::Point"), "{h}");
    let h = t.hover("main.cpp", "q.|length()");
    assert!(
        h.contains("double geo::Point::length() const") && h.contains("Distance from the origin"),
        "{h}"
    );
    let h = t.hover("main.cpp", "geo::|Point p");
    assert!(
        h.contains("struct geo::Point") && h.contains("A point in the plane"),
        "{h}"
    );
    let h = t.hover("main.cpp", "circle->|area()");
    assert!(h.contains("area"), "{h}");
    let h = t.hover("main.cpp", "auto |circle =");
    assert!(h.contains("std::unique_ptr<geo::Circle>"), "{h}");
    let h = t.hover("main.cpp", "geo::Color::|Green");
    assert!(h.contains("Green = 4"), "{h}");
    let h = t.hover("main.cpp", "pts.|push_back(p)");
    assert!(h.contains("push_back(const geo::Point& value)"), "{h}");
}

#[test]
fn macro_hover_expands() {
    let mut t = project();
    let h = t.hover("main.cpp", "double s = |SQUARE(a);");
    assert!(h.contains("#define SQUARE(x) ((x) * (x))"), "{h}");
    assert!(h.contains("((a) * (a))"), "{h}");
}

#[test]
fn number_hover() {
    let mut t = T::new();
    t.open("n.c", "int x = 0x1F;\n");
    let h = t.hover("n.c", "0x|1F");
    assert!(h.contains("31") && h.contains("0b11111"), "{h}");
}

#[test]
fn member_completion_through_templates() {
    let mut t = project();
    let complete = |t: &mut T, line: &str| -> Vec<String> {
        let src = MAIN_CPP.replace("    return n +", &format!("    {line}\n    return n +"));
        t.open("main.cpp", &src);
        t.labels("main.cpp", &format!("{line}|\n"))
    };
    let labels = complete(&mut t, "pts[0].");
    assert!(
        labels.contains(&"x".into()) && labels.contains(&"length".into()),
        "{labels:?}"
    );
    let labels = complete(&mut t, "named.");
    assert!(
        labels.contains(&"find".into()) && labels.contains(&"insert".into()),
        "{labels:?}"
    );
    let labels = complete(&mut t, "named.begin()->second.");
    assert!(labels.contains(&"y".into()), "{labels:?}");
    let labels = complete(&mut t, "circle->");
    assert!(
        labels.contains(&"radius".into())
            && labels.contains(&"area".into())
            && labels.contains(&"name".into()),
        "{labels:?}"
    );
    let labels = complete(&mut t, "circle->name().");
    assert!(labels.contains(&"substr".into()), "{labels:?}");
    let labels = complete(&mut t, "geo::Color::");
    assert!(
        labels.contains(&"Red".into()) && labels.contains(&"Blue".into()),
        "{labels:?}"
    );
    // `.` on a pointer offers members with a fix to `->`.
    let src = MAIN_CPP.replace("    return n +", "    shape.\n    return n +");
    t.open("main.cpp", &src);
    let v = t.at("textDocument/completion", "main.cpp", "shape.|\n");
    let area = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "area")
        .cloned()
        .expect("area");
    assert_eq!(area["additionalTextEdits"][0]["newText"], "->");
}

#[test]
fn scope_and_namespace_completion() {
    let mut t = project();
    let src = MAIN_CPP.replace(
        "    return n +",
        "    geo::\n    std::vec\n    cir\n    return n +",
    );
    t.open("main.cpp", &src);
    let labels = t.labels("main.cpp", "    geo::|\n");
    assert!(
        labels.contains(&"Point".into())
            && labels.contains(&"Circle".into())
            && labels.contains(&"count".into()),
        "{labels:?}"
    );
    let labels = t.labels("main.cpp", "std::vec|\n");
    assert!(labels.contains(&"vector".into()), "{labels:?}");
    let labels = t.labels("main.cpp", "    cir|\n");
    assert!(labels.contains(&"circle".into()), "{labels:?}");
}

#[test]
fn include_and_directive_completion() {
    let mut t = project();
    t.file(
        "include/util/strings.h",
        "#pragma once\nint util_len(const char*);\n",
    );
    let src = format!("#include \"sh\n#include <vec\n#inc\n{MAIN_CPP}");
    t.open("main.cpp", &src);
    let labels = t.labels("main.cpp", "#include \"sh|\n");
    assert!(labels.contains(&"shapes.h".into()), "{labels:?}");
    let labels = t.labels("main.cpp", "#include <vec|\n");
    assert!(labels.contains(&"vector".into()), "{labels:?}");
    let labels = t.labels("main.cpp", "#inc|\n");
    assert!(
        labels.iter().any(|l| l.starts_with("include")),
        "{labels:?}"
    );
}

#[test]
fn definition_toggles_between_declaration_and_definition() {
    let mut t = project();
    t.open("shapes.cpp", SHAPES_CPP);
    t.open("shapes.h", SHAPES_H);
    // Use → definition in the source file.
    let d = t.def_line("main.cpp", "q.|length()");
    assert_eq!(d, vec![("shapes.cpp".to_string(), 5)]);
    // Declaration → definition and back.
    let d = t.def_line("shapes.h", "double |length() const;");
    assert_eq!(d, vec![("shapes.cpp".to_string(), 5)]);
    let d = t.def_line("shapes.cpp", "double Point::|length() const {");
    assert_eq!(d, vec![("shapes.h".to_string(), 12)]);
    // Types, includes.
    let d = t.def_line("main.cpp", "geo::|Circle>(p");
    assert_eq!(d, vec![("shapes.h".to_string(), 25)]);
    let d = t.def_line("main.cpp", "#include \"sha|pes.h\"");
    assert_eq!(d, vec![("shapes.h".to_string(), 0)]);
    // Member initializers and members used in a method body.
    let d = t.def_line("shapes.cpp", ": |center(c)");
    assert_eq!(d, vec![("shapes.h".to_string(), 29)]);
    let d = t.def_line("shapes.cpp", "|name_ = \"circle\"");
    assert_eq!(d, vec![("shapes.h".to_string(), 22)]);
}

#[test]
fn references_and_rename_across_files() {
    let mut t = project();
    let v = t.at(
        "textDocument/references",
        "shapes.h",
        "virtual double |area() const = 0;",
    );
    let files: Vec<String> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            l["uri"]
                .as_str()
                .unwrap()
                .rsplit('/')
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    assert!(files.contains(&"main.cpp".to_string()), "{v}");
    let v = t.at("textDocument/references", "shapes.h", "    double |radius;");
    assert_eq!(v.as_array().unwrap().len(), 4, "{v}");
    let v = t.req("textDocument/rename", json!({"textDocument": {"uri": T::uri("shapes.h")}, "position": t.pos("shapes.h", "    double |radius;"), "newName": "r"}));
    let changes = v["changes"].as_object().unwrap();
    let n: usize = changes.values().map(|e| e.as_array().unwrap().len()).sum();
    assert_eq!(n, 4, "{v}");
    // Locals stay local.
    let v = t.at(
        "textDocument/references",
        "main.cpp",
        "geo::Point |p{1, 2};",
    );
    assert_eq!(v.as_array().unwrap().len(), 5, "{v}");
    // Standard library names cannot be renamed.
    let v = t.at(
        "textDocument/prepareRename",
        "main.cpp",
        "pts.|push_back(p)",
    );
    assert!(v.is_null());
}

#[test]
fn signature_help_instantiates_templates() {
    let mut t = project();
    let src = MAIN_CPP.replace(
        "    return n +",
        "    pts.insert(pts.begin(), \n    return n +",
    );
    t.open("main.cpp", &src);
    let v = t.at(
        "textDocument/signatureHelp",
        "main.cpp",
        "pts.insert(pts.begin(), |\n",
    );
    let sigs = v["signatures"].as_array().unwrap();
    assert!(
        sigs.iter().any(|s| s["label"]
            .as_str()
            .unwrap()
            .contains("const geo::Point& value")),
        "{v}"
    );
    assert_eq!(v["activeParameter"], 1);
    let v = t.at("textDocument/signatureHelp", "main.cpp", "SQUARE(|a)");
    assert_eq!(v["signatures"][0]["label"], "SQUARE(x)");
}

#[test]
fn semantic_tokens_and_inactive_code() {
    let mut t = project();
    let v = t.req(
        "textDocument/semanticTokens/full",
        json!({"textDocument": {"uri": T::uri("main.cpp")}}),
    );
    let data = v["data"].as_array().unwrap();
    assert!(data.len() > 50 * 5, "{}", data.len());
    let mut line = 0;
    let mut found_comment = false;
    let mut found_macro = false;
    for c in data.chunks(5) {
        let (dl, ty) = (c[0].as_u64().unwrap(), c[3].as_u64().unwrap());
        line += dl;
        if ty == 13 && line == 8 {
            found_comment = true;
        }
        if ty == 12 && line == 27 {
            found_macro = true;
        }
    }
    assert!(found_comment && found_macro);
}

#[test]
fn diagnostics_report_only_certain_errors() {
    let mut t = project();
    let bad = r#"#include "shapes.h"
#include "missing.h"
#include <some/third_party.h>
namespace geo {
double Point::distance() const { return 0; }
}
void f(geo::Point* pp, geo::Point p, std::vector<int> v, geo::Circle c) {
    pp.x = 1;
    p.z = 2;
    p->x = 3;
    v.frobnicate();
    c.radius = 1;
    c.center.x = 2;
    c.name();
    int a = 0, b = 1;
    if (a = b) {}
    if ((a = b)) {}
    if (int k = a) {}
}
"#;
    t.open("bad.cpp", bad);
    let d = t.diags("bad.cpp");
    let has = |s: &str| d.iter().any(|m| m.contains(s));
    assert!(has("'missing.h' not found"), "{d:?}");
    assert!(!has("third_party"), "{d:?}");
    assert!(has("Out-of-line definition of 'distance'"), "{d:?}");
    assert!(has("'geo::Point*' is a pointer"), "{d:?}");
    assert!(has("No member named 'z' in 'geo::Point'"), "{d:?}");
    assert!(has("'geo::Point' is not a pointer"), "{d:?}");
    // The standard library model is incomplete: never an error.
    assert!(!has("frobnicate"), "{d:?}");
    assert!(has("assignment as a condition"), "{d:?}");
    assert_eq!(
        d.iter().filter(|m| m.contains("assignment")).count(),
        1,
        "{d:?}"
    );
    assert_eq!(d.len(), 6, "{d:?}");
    // The clean project has none.
    assert!(t.diags("main.cpp").is_empty(), "{:?}", t.diags("main.cpp"));
    assert!(
        t.diags("shapes.cpp").is_empty(),
        "{:?}",
        t.diags("shapes.cpp")
    );
    assert!(t.diags("shapes.h").is_empty(), "{:?}", t.diags("shapes.h"));
    // Quick fix for `.` on a pointer.
    let v = t.req("textDocument/codeAction", json!({"textDocument": {"uri": T::uri("bad.cpp")}, "range": {"start": t.pos("bad.cpp", "pp|.x"), "end": t.pos("bad.cpp", "pp|.x")}, "context": {"diagnostics": []}}));
    assert!(
        v.as_array()
            .unwrap()
            .iter()
            .any(|a| a["title"] == "Replace '.' with '->'"),
        "{v}"
    );
}

#[test]
fn symbols_and_structure() {
    let mut t = project();
    let v = t.req(
        "textDocument/documentSymbol",
        json!({"textDocument": {"uri": T::uri("shapes.h")}}),
    );
    let ns = &v[0];
    assert_eq!(ns["name"], "geo");
    let kids: Vec<&str> = ns["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(
        kids.contains(&"Point") && kids.contains(&"Circle") && kids.contains(&"Color"),
        "{kids:?}"
    );
    let v = t.req("workspace/symbol", json!({"query": "circ"}));
    assert!(
        v.as_array().unwrap().iter().any(|s| s["name"] == "Circle"),
        "{v}"
    );
    let v = t.req(
        "textDocument/foldingRange",
        json!({"textDocument": {"uri": T::uri("main.cpp")}}),
    );
    assert!(v.as_array().unwrap().len() >= 5, "{v}");
    let v = t.req(
        "textDocument/documentLink",
        json!({"textDocument": {"uri": T::uri("main.cpp")}}),
    );
    assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
    let v = t.req("textDocument/selectionRange", json!({"textDocument": {"uri": T::uri("main.cpp")}, "positions": [t.pos("main.cpp", "p + |p;")]}));
    assert!(v[0]["parent"]["parent"].is_object(), "{v}");
}

#[test]
fn hierarchies_and_implementations() {
    let mut t = project();
    let v = t.at(
        "textDocument/implementation",
        "shapes.h",
        "virtual double |area() const = 0;",
    );
    assert_eq!(v.as_array().unwrap().len(), 1, "{v}");
    assert!(v[0]["uri"].as_str().unwrap().ends_with("shapes.cpp"));
    let v = t.at(
        "textDocument/prepareTypeHierarchy",
        "shapes.h",
        "class |Shape {",
    );
    let item = v[0].clone();
    let subs = t.req("typeHierarchy/subtypes", json!({"item": item}));
    assert_eq!(subs[0]["name"], "Circle", "{subs}");
    let v = t.at(
        "textDocument/prepareCallHierarchy",
        "shapes.cpp",
        "int |count(const PointList& pts)",
    );
    let item = v[0].clone();
    let calls = t.req("callHierarchy/incomingCalls", json!({"item": item}));
    assert_eq!(calls[0]["from"]["name"], "main", "{calls}");
    let v = t.at(
        "textDocument/prepareCallHierarchy",
        "main.cpp",
        "int |main(",
    );
    let out = t.req("callHierarchy/outgoingCalls", json!({"item": v[0].clone()}));
    let names: Vec<&str> = out
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["to"]["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"count") && names.contains(&"area"),
        "{names:?}"
    );
}

#[test]
fn inlay_hints_name_parameters_and_types() {
    let mut t = project();
    let v = t.req("textDocument/inlayHint", json!({"textDocument": {"uri": T::uri("main.cpp")}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": 100, "character": 0}}}));
    let labels: Vec<String> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["label"].as_str().unwrap().to_string())
        .collect();
    assert!(labels.contains(&": geo::Point".to_string()), "{labels:?}");
    assert!(
        labels.contains(&": std::unique_ptr<geo::Circle>".to_string()),
        "{labels:?}"
    );
}

#[test]
fn code_actions_add_includes_and_definitions() {
    let mut t = T::new();
    t.file(
        "lib/math_utils.h",
        "#pragma once\nint clamp_int(int v, int lo, int hi);\n",
    );
    t.open(
        "app.cpp",
        "int main() {\n    return clamp_int(5, 0, 3);\n}\n",
    );
    let v = t.req("textDocument/codeAction", json!({"textDocument": {"uri": T::uri("app.cpp")}, "range": {"start": t.pos("app.cpp", "clamp_|int(5"), "end": t.pos("app.cpp", "clamp_|int(5")}, "context": {"diagnostics": []}}));
    let titles: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["title"].as_str().unwrap())
        .collect();
    assert!(
        titles.contains(&"Add #include \"lib/math_utils.h\""),
        "{titles:?}"
    );
    // Generate a missing definition into the source file.
    let mut t = T::new();
    t.open("widget.h", "#pragma once\nclass Widget {\npublic:\n    int size(int scale = 1) const;\n    void draw();\n};\n");
    t.file(
        "widget.cpp",
        "#include \"widget.h\"\n\nvoid Widget::draw() {}\n",
    );
    let v = t.req("textDocument/codeAction", json!({"textDocument": {"uri": T::uri("widget.h")}, "range": {"start": t.pos("widget.h", "int |size("), "end": t.pos("widget.h", "int |size(")}, "context": {"diagnostics": []}}));
    let action = v
        .as_array()
        .unwrap()
        .iter()
        .find(|a| {
            a["title"]
                .as_str()
                .unwrap()
                .starts_with("Generate definition")
        })
        .expect("generate");
    let edit = &action["edit"]["changes"][T::uri("widget.cpp")][0]["newText"];
    assert!(
        edit.as_str()
            .unwrap()
            .contains("int Widget::size(int scale) const\n{\n    return {};\n}"),
        "{edit}"
    );
}

#[test]
fn c_code_with_typedef_structs() {
    let mut t = T::new();
    let src = r#"#include <stdio.h>
#include <stdlib.h>
typedef struct node {
    int value;
    struct node* next;
} Node;

static Node* push(Node* head, int v) {
    Node* n = malloc(sizeof *n);
    n->value = v;
    n->next = head;
    return n;
}

int main(void) {
    Node* list = NULL;
    list = push(list, 1);
    list->next->
    printf("%d\n", list->value);
    FILE* f = fopen("x", "r");
    return 0;
}
"#;
    t.open("list.c", src);
    let labels = t.labels("list.c", "list->next->|\n");
    assert!(
        labels.contains(&"value".into()) && labels.contains(&"next".into()),
        "{labels:?}"
    );
    t.open("list.c", &src.replace("    list->next->\n", ""));
    let h = t.hover("list.c", "|printf(\"%d");
    assert!(h.contains("int printf(const char* format, ...)"), "{h}");
    let v = t.at(
        "textDocument/signatureHelp",
        "list.c",
        "fopen(\"x\", |\"r\")",
    );
    assert_eq!(v["activeParameter"], 1, "{v}");
}

#[test]
fn incremental_edits_are_applied_lazily() {
    let mut t = T::new();
    t.open("e.cpp", "int alpha = 1;\nint beta = alpha;\n");
    let uri = T::uri("e.cpp");
    t.s.update(
        Update {
            uri: uri.clone(),
            version: Some(2),
            range: Some([4, 9]),
            config: false,
            ..Default::default()
        },
        "gamma",
    );
    t.s.update(
        Update {
            uri: uri.clone(),
            version: Some(3),
            range: Some([26, 31]),
            config: false,
            ..Default::default()
        },
        "gamma",
    );
    t.texts
        .insert(uri.clone(), "int gamma = 1;\nint beta = gamma;\n".into());
    let d = t.def_line("e.cpp", "beta = gam|ma");
    assert_eq!(d, vec![("e.cpp".to_string(), 0)]);
}

#[test]
fn compile_commands_supply_include_paths_and_defines() {
    let mut t = T::new();
    t.file("third/inc/lib.h", "#pragma once\nint lib_fn(int);\n");
    t.file(
        "build/compile_commands.json",
        r#"[{"directory":"c:/proj/build","command":"g++ -I../third/inc -DFEATURE=1 -c ../app.cpp","file":"../app.cpp"}]"#,
    );
    t.open(
        "app.cpp",
        "#include <lib.h>\n#if FEATURE\nint on = lib_fn(1);\n#else\nint off;\n#endif\n",
    );
    let d = t.def_line("app.cpp", "lib_|fn(1)");
    assert_eq!(d, vec![("lib.h".to_string(), 1)]);
    let v = t.req(
        "textDocument/semanticTokens/full",
        json!({"textDocument": {"uri": T::uri("app.cpp")}}),
    );
    let data = v["data"].as_array().unwrap();
    let mut line = 0;
    let mut inactive = Vec::new();
    for c in data.chunks(5) {
        line += c[0].as_u64().unwrap();
        if c[3].as_u64().unwrap() == 13 {
            inactive.push(line);
        }
    }
    assert_eq!(inactive, vec![4], "{data:?}");
}

#[test]
fn sidebar_views() {
    let mut t = project();
    let p = |t: &T, view: &str, needle: &str| json!({"view": view, "textDocument": {"uri": T::uri("main.cpp")}, "position": t.pos("main.cpp", needle)});
    let v = t.req("vtcode/sidebar", p(&t, "outline", "|int main"));
    assert!(
        v.as_array().unwrap().iter().any(|r| r["label"] == "main"),
        "{v}"
    );
    let v = t.req("vtcode/inspect", p(&t, "class", "auto |circle"));
    let labels: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&"geo::Circle") && labels.contains(&"radius") && labels.contains(&"Bases"),
        "{labels:?}"
    );
    let v = t.req("vtcode/inspect", p(&t, "uses", "geo::Point |p{"));
    assert!(v.as_array().unwrap().len() >= 7, "{v}");
    let v = t.req("vtcode/inspect", p(&t, "calls", "int |main("));
    assert!(
        v.as_array().unwrap().iter().any(|r| r["label"] == "count"),
        "{v}"
    );
    let v = t.req("vtcode/sidebar", p(&t, "includes", "|int main"));
    assert!(
        v.as_array()
            .unwrap()
            .iter()
            .any(|r| r["label"] == "shapes.h"),
        "{v}"
    );
}

#[test]
fn nested_namespace_definitions_and_local_using_directives() {
    let mut t = T::new();
    t.file("err.h", "#pragma once\nnamespace llvm {\nclass Error { public: static Error success(); };\nnamespace support { int endian(); }\n}\n");
    let src = "#include \"err.h\"\nnamespace llvm::jitlink::i386 {\ninline Error fixup(int k) {\n    using namespace i386;\n    using namespace llvm::support;\n    switch (k) { default: break; }\n    int e = endian();\n    \n    return Error::success();\n}\n}\n";
    t.open("i386.h", src);
    let started = std::time::Instant::now();
    let h = t.hover("i386.h", "return |Error::success");
    assert!(h.contains("class llvm::Error"), "{h}");
    let d = t.def_line("i386.h", "|endian();");
    assert_eq!(d, vec![("err.h".to_string(), 3)]);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let labels = t.labels("i386.h", "    |\n    return");
    assert!(
        labels.contains(&"Error".into()) && labels.contains(&"endian".into()),
        "{labels:?}"
    );
}

#[test]
fn oversized_responses_are_trimmed_to_the_host_limit() {
    use crate::server::{MAX_RESPONSE, fit_response};
    let loc = json!({"uri": "file:///c:/proj/a_rather_long_path/to/some/file.cpp", "range": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 9}}});
    let refs = Value::Array(vec![loc; 40_000]);
    let fitted = fit_response(refs);
    let n = fitted.as_array().unwrap().len();
    assert!(
        n > 10_000 && serde_json::to_vec(&fitted).unwrap().len() <= MAX_RESPONSE,
        "{n}"
    );
    let tokens = json!({"data": (0..2_000_000u32).map(|i| i % 97).collect::<Vec<_>>()});
    let fitted = fit_response(tokens);
    let data = fitted["data"].as_array().unwrap();
    assert!(data.len().is_multiple_of(5) && data.len() > 100_000);
    let edit = json!({"changes": {"file:///a.cpp": vec![json!({"range": {"start": {"line": 1, "character": 1}, "end": {"line": 1, "character": 3}}, "newText": "xyz"}); 30_000]}});
    assert!(serde_json::to_vec(&fit_response(edit)).unwrap().len() <= MAX_RESPONSE);
}

#[test]
fn class_view_lists_each_member_once_with_its_class_declaration() {
    let mut t = T::new();
    t.file("shape.h", "#pragma once\nstruct Shape { virtual double area() const = 0; virtual ~Shape(); };\nstruct Circle : Shape {\n    double area() const override;\n    double r;\n};\n");
    t.file(
        "shape.cpp",
        "#include \"shape.h\"\ndouble Circle::area() const { return r * r; }\n",
    );
    t.open(
        "main.cpp",
        "#include \"shape.h\"\nint main() { Circle c; return c.area(); }\n",
    );
    let p = json!({"view": "class", "textDocument": {"uri": T::uri("main.cpp")}, "position": t.pos("main.cpp", "Circle |c;")});
    let rows = t.req("vtcode/inspect", p.clone());
    let rows = rows.as_array().unwrap();
    let at = rows.iter().position(|r| r["label"] == "Methods").unwrap();
    assert_eq!(rows[at]["detail"], "1", "{rows:?}");
    assert_eq!(rows[at + 1]["label"], "area");
    assert!(
        rows[at + 1]["detail"]
            .as_str()
            .unwrap()
            .contains("override"),
        "{rows:?}"
    );
    // Cursor views answer only `vtcode/inspect`, document views only
    // `vtcode/sidebar`: the host shows both lists one above the other.
    assert_eq!(t.req("vtcode/sidebar", p), json!([]));
    let outline = json!({"view": "outline", "textDocument": {"uri": T::uri("main.cpp")}, "position": t.pos("main.cpp", "Circle |c;")});
    assert_eq!(t.req("vtcode/inspect", outline), json!([]));
}

/// Large scopes are searched through a name index: it must find what a scan
/// of the scope finds, in declaration order, in every scope.
#[test]
fn scope_name_index_matches_a_scan() {
    let mut src = String::new();
    for i in 0..40 {
        src.push_str(&format!("int g{i};\nvoid f(int x{i});\n"));
    }
    src.push_str("int f(double);\nstruct S {\n");
    for i in 0..20 {
        src.push_str(&format!("  int m{i};\n"));
    }
    src.push_str("  int f;\n};\nint main() { int g3 = 1; int x0 = g3; return f(x0); }\n");
    let doc = crate::parse::Doc::parse(src, true, &crate::pp::Env::default(), true);
    let mut checked = 0;
    for (s, scope) in doc.scopes.iter().enumerate() {
        let mut names: Vec<&str> = scope
            .decls
            .iter()
            .map(|&d| doc.name(&doc.decls[d as usize]))
            .collect();
        names.extend(["missing", ""]);
        for name in names {
            let scan: Vec<u32> = scope
                .decls
                .iter()
                .copied()
                .filter(|&d| doc.name(&doc.decls[d as usize]) == name)
                .collect();
            let indexed: Vec<u32> = doc.named_in(s as u32, name).collect();
            assert_eq!(indexed, scan, "{name} in scope {s}");
            checked += 1;
        }
    }
    assert!(checked > 100);
    // Overloads come back in declaration order.
    let fs: Vec<u32> = doc.named_in(0, "f").collect();
    assert!(fs.len() >= 41 && fs.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn lookups_in_large_scopes_find_the_innermost_declaration() {
    let mut src = String::new();
    for i in 0..40 {
        src.push_str(&format!("int g{i};\n"));
    }
    src.push_str("int main() {\n  int g3 = 1;\n  return g3;\n}\nint other() { return g3; }\n");
    let mut t = T::new();
    t.open("big.cpp", &src);
    let lines = |v: Vec<(String, u64)>| v.into_iter().map(|d| d.1).collect::<Vec<_>>();
    // The local in main shadows the global; other() sees the global.
    assert_eq!(lines(t.def_line("big.cpp", "  return |g3;\n}")), [41]);
    assert_eq!(lines(t.def_line("big.cpp", "{ return |g3; }")), [3]);
}

/// The host's side of an on-demand index: it sends the files a search finds.
#[test]
fn on_demand_answers_ask_for_the_files_they_need() {
    let mut t = T::new();
    t.req("initialize", json!({"vtcode": {"onDemand": true}}));
    let place =
        |t: &mut T, name: &str, project: &str, includes: &[(&str, &str)], open, text: &str| {
            let includes = includes
                .iter()
                .map(|(a, b)| (a.to_string(), T::uri(b)))
                .collect();
            t.texts.insert(T::uri(name), text.to_string());
            t.s.update(
                Update {
                    uri: T::uri(name),
                    version: open,
                    project: Some(T::uri(project)),
                    includes,
                    ..Default::default()
                },
                text,
            );
        };
    let log = [("\"log.h", "lib/log.h")];
    place(
        &mut t,
        "app/main.c",
        "app",
        &log,
        Some(1),
        "#include \"log.h\"\nstatic int own(void) { return 0; }\nint main(void) { int n = own(); return log_it(n) + gone(); }\n",
    );
    place(
        &mut t,
        "lib/log.h",
        "lib",
        &[],
        None,
        "int log_it(int level);\n",
    );
    // Another program with functions of the same names.
    place(
        &mut t,
        "other/x.c",
        "other",
        &[],
        None,
        "int log_it(int level) { return 9; }\nint gone(void) { return 1; }\n",
    );
    let needs = |look: &str, word: &str| json!({"vtcodeNeeds": {"look": look, "words": [word]}});
    let searched = |t: &mut T, look: &str, word: &str| {
        t.req("vtcode/searched", json!({"look": look, "words": [word]}));
    };
    // Nothing to look for: a local, and a function of this file.
    assert_eq!(
        t.def_line("app/main.c", "return log_it(|n)"),
        [("main.c".to_string(), 2)]
    );
    assert_eq!(
        t.def_line("app/main.c", "n = o|wn"),
        [("main.c".to_string(), 1)]
    );
    let refs = t.at("textDocument/references", "app/main.c", "n = o|wn");
    assert_eq!(refs.as_array().unwrap().len(), 2);
    // Only declared here: where is it defined?
    let ask = t.at("textDocument/definition", "app/main.c", "log|_it");
    assert_eq!(ask, needs("definitions", "log_it"));
    place(
        &mut t,
        "lib/log.c",
        "lib",
        &log,
        None,
        "#include \"log.h\"\nint log_it(int level) { return level; }\n",
    );
    searched(&mut t, "definitions", "log_it");
    assert_eq!(
        t.def_line("app/main.c", "log|_it"),
        [("log.c".to_string(), 1)]
    );
    // Unknown here, and found nowhere: the search is not repeated.
    let ask = t.at("textDocument/definition", "app/main.c", "go|ne");
    assert_eq!(ask, needs("definitions", "gone"));
    searched(&mut t, "definitions", "gone");
    assert!(t.def_line("app/main.c", "go|ne").is_empty());
    // A library function is used by programs this one does not know.
    let ask = t.at("textDocument/references", "app/main.c", "log|_it");
    assert_eq!(ask, needs("everywhere", "log_it"));
    place(
        &mut t,
        "gui/gui.c",
        "gui",
        &log,
        None,
        "#include \"log.h\"\nint gui(void) { return log_it(3); }\n",
    );
    searched(&mut t, "everywhere", "log_it");
    let refs = t.at("textDocument/references", "app/main.c", "log|_it");
    let files: Vec<&str> = refs
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap().rsplit('/').next().unwrap())
        .collect();
    assert!(
        files.contains(&"gui.c") && files.contains(&"log.c"),
        "{files:?}"
    );
    assert!(!files.contains(&"x.c"), "{files:?}");
    // A cut-off search must not become half a rename.
    t.req(
        "vtcode/searched",
        json!({"look": "everywhere", "words": ["log_it"], "limited": true}),
    );
    let mut rename = json!({"textDocument": {"uri": T::uri("app/main.c")},
        "position": t.pos("app/main.c", "log|_it"), "newName": "log_all"});
    assert_eq!(
        t.req("textDocument/rename", rename.clone()),
        needs("everywhere", "log_it")
    );
    rename["vtcodeFinal"] = json!(true);
    assert!(t.req("textDocument/rename", rename.clone())["vtcodeError"].is_string());
    searched(&mut t, "everywhere", "log_it");
    let edits = t.req("textDocument/rename", rename);
    assert_eq!(edits["changes"].as_object().unwrap().len(), 4);
    // Files changed: old searches prove nothing.
    t.req("vtcode/searched", json!({"reset": true}));
    let ask = t.at("textDocument/definition", "app/main.c", "go|ne");
    assert_eq!(ask, needs("definitions", "gone"));
}

#[test]
fn editing_an_include_line_changes_what_is_visible() {
    let mut t = T::new();
    t.file("a.h", "int from_a;\n").file("b.h", "int from_b;\n");
    t.open("m.c", "#include \"a.h\"\nint x;\n");
    t.s.flush();
    assert_eq!(t.s.ix.includes(t.s.ix.id(&T::uri("m.c")).unwrap()).len(), 1);
    t.open("m.c", "#include \"b.h\"\n#include \"a.h\"\nint x;\n");
    t.s.flush();
    let id = |t: &T, name: &str| t.s.ix.id(&T::uri(name)).unwrap();
    let m = id(&t, "m.c");
    assert_eq!(
        *t.s.ix.includes(m),
        [Some(id(&t, "b.h")), Some(id(&t, "a.h"))]
    );
    assert!(t.s.ix.closure(m).contains(&id(&t, "b.h")));
}
