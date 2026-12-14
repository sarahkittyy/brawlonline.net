//! The crate's tests in one binary: each TypeScript `*.test.ts` case under its own name (snake_case)
//! in a module named after the file, and the golden files (tests/golden, made by the TypeScript).

#[path = "port/support.rs"]
mod support;

#[path = "port/ini_file.rs"]
mod ini_file;
#[path = "port/js.rs"]
mod js;
#[path = "port/node_path.rs"]
mod node_path;
