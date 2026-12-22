//! A self-contained C and C++ language server for VTCode. Everything runs
//! inside the extension: a forgiving parser, a three-valued preprocessor,
//! a workspace index, name lookup, a small type evaluator and a bundled
//! model of the standard library.
// A hand-written parser: parallel branches that read the same are kept
// for clarity, and index tables use nested types.
#![allow(
    clippy::type_complexity,
    clippy::if_same_then_else,
    clippy::question_mark,
    clippy::field_reassign_with_default
)]
pub mod check;
pub mod complete;
pub mod config;
pub mod expand;
pub mod fast;
pub mod features;
pub mod index;
pub mod lex;
pub mod needs;
pub mod parse;
pub mod pp;
pub mod resolve;
pub mod semantic;
pub mod server;
pub mod stdlib;
pub mod text;
pub mod types;
pub mod views;

/// Larger documents are indexed as empty.
pub const MAX_DOC: usize = 8 << 20;

pub use server::Server;

thread_local! {
    static FUEL_AT_START: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
}

/// Note the host's budget when a request starts.
pub fn start_metering() {
    FUEL_AT_START.with(|f| f.set(vtcode_extension_api::language::fuel_remaining()));
}

/// True when a sixth of the request's budget is left: stop widening the
/// search and return what was found. The host restarts a provider that runs out.
pub fn low_fuel() -> bool {
    let start = FUEL_AT_START.with(|f| f.get());
    start != u64::MAX && vtcode_extension_api::language::fuel_remaining() < start / 6
}

vtcode_extension_api::language_server!(server::Server);

#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn vtcode_activate() -> i32 {
    0
}

#[cfg(test)]
mod tests;
