# C/C++ Navigator for VTCode

A C and C++ language server written from scratch in Rust and run by VTCode as
a sandboxed Wasm extension. It needs no clangd, compiler or other external
tool. VTCode API 3 runs the index in a background worker. Use it with VTCode
newer than 0.24.0, which loads sources on demand. Older versions down to
0.22.0 also run it, but index the whole workspace.

## What it indexes

Only what you open and what relates to it, so a workspace with hundreds of
projects costs no more than one:

- An open file brings the headers it includes, directly or not, and its
  matching header or source file. Nothing else in the folder is read.
- **Go to definition** on a function that is only declared so far searches
  the text of the project for that one name, then the projects it includes
  from, then the workspace. Only files that seem to define it are loaded.
- **References**, **rename**, **implementations** and **callers** search for
  the name the same way, also in every program that includes the header it
  comes from. In a very large workspace a list can stop early, with a note
  in the sources picker; asking again goes on from there. If the search
  cannot cover everything, rename refuses instead of changing half of the
  uses.
- **Workspace symbols** search from three letters on.

Each file belongs to the project whose build file (`Makefile`,
`CMakeLists.txt`, `compile_commands.json`, a Visual Studio solution,
and others) is nearest above it, with that project's include paths and
defines. Names in unrelated programs do not mix. Over SSH the server follows
the includes and searches; one reply carries a whole include chain.

## What it does

- **Completion** for members through `.`, `->` and `::`, also through
  templates, typedefs, `auto`, range-for variables, structured bindings,
  smart pointers and the standard containers. Scope completion covers
  locals, class members, namespaces and `using` directives. `.` on a pointer
  offers members and fixes it to `->`. A name from a header you have not
  included is offered with an edit that adds the `#include`. Also
  `#include` paths, preprocessor directives, keywords and snippets.
- **Hover** shows the declaration with deduced types (`auto` resolves to
  `std::unique_ptr<geo::Circle>`, not `auto`), the doc comment, the
  container, enumerator values, number conversions and macro expansions.
- **Signature help** for functions, methods, constructors, `operator()` and
  function-like macros, with template arguments substituted.
- **Go to definition and declaration**, which toggle between a declaration
  in a header and its definition in a source file. Also **type definition**,
  **implementations** of virtual methods, and `#include` targets.
- **References**, **document highlight** and **rename** across files. Local
  variables stay local. Standard library names cannot be renamed.
- **Call and type hierarchies**, **document and workspace symbols**,
  **folding**, **selection ranges** and **document links**.
- **Semantic highlighting**, which shows code in inactive `#if` branches as
  comments. **Inlay hints** show deduced types and parameter names.
- **Diagnostics** only where the result is certain: unresolved quoted
  includes, `.` on a pointer and `->` on an object, unknown members of
  fully known workspace classes, out-of-line definitions with no
  declaration, and `=` in a condition. Each has a quick fix where one
  exists.
- **Code actions**: add a missing `#include`, generate a definition for a
  declared function in the matching source file, or generate all missing
  definitions of a class.

## Sidebar views

Click **C++** in the activity bar (**◈** in VTCode 0.23.0 and older), run
**View: Show C/C++ Navigator**, or right-click in the editor:

- **Browse → Outline**: includes, macros and declarations in this file.
- **Browse → Includes**: what this file includes, who includes it, and the
  build settings in use.
- **Browse → Files**: loaded sources by folder, include paths and defines.
  Choose a folder or a file list (`*.f`, `*.files`) there if the project was
  not recognised.
- **Symbols → Class**: bases, members by kind, inherited members and
  derived classes. Follow a base or derived class to explore it.
- **Symbols → Calls**: callers, each expandable to its call sites, and the
  functions this one calls.
- **Symbols → Uses**: uses by file, with reads and writes, in this project
  and those it includes from. **Find References** also covers other programs.

Class, Calls and Uses share their navigation trail, so you can move from a
class to a method's callers to a variable's uses and back.

## Build settings

The extension reads include paths, defines and the language standard from
these files in the project folder and the folders above it:

- `compile_commands.json`, `build/compile_commands.json`,
  `out/compile_commands.json`, `cmake-build-debug/compile_commands.json`
  and `cmake-build-release/compile_commands.json`
- `compile_flags.txt`
- `.vscode/c_cpp_properties.json`

The files are watched for changes. Include paths also come from `-I` flags in
Makefiles and from `include_directories` in CMake files. Without any of
them, includes resolve relative to the including file, through conventional
`include`, `inc` and `src` folders, by path within the project, and in
neighbouring projects.

The preprocessor is three-valued. A condition that depends on a macro with
no known value keeps both branches live. Only branches that are certainly
inactive are dimmed.

## Standard library

The extension bundles compact models of the C library and the C++
standard library: containers, strings, smart pointers, `optional`,
`variant`, algorithms, streams, chrono, threads, `filesystem`, `format`
and more. Code that uses them completes and resolves without any system
headers. Headers outside the workspace are never read. Copies inside the
workspace, such as a vendored SDK, are indexed like any other source.

## Limits

The index holds up to 8,192 files and 32 MiB of sources. Beyond 24 MiB, what
earlier searches brought in is dropped again. Searches over the workspace stop early when a request's budget runs
low and mark the count with `+`. In very large files, diagnostics and
semantic colouring cover as much of the file as that budget allows. Overload resolution and template deduction
are approximate. The extension never reports an error that depends on them.

## Build

```powershell
python build.py
```

This runs the tests and writes `cpp.wasm`. To try a local build, copy
`extension.json` and `cpp.wasm` into a folder under VTCode's extensions
directory.

For a native stress run over a project, which drives every request kind at
many positions and reports panics and slow requests:

```powershell
cargo run --profile harness --example serve -- C:\path\to\project
```

## License

MIT
