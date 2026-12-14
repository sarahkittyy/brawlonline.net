//! The repositories against the TypeScript's answers (tests/golden/queries.golden.ts), with this
//! system's folder separator. golden_queries_other_sep.rs has the other system's.

mod common;

#[test]
fn every_repository_function_compiles_and_answers_as_the_typescript_did() {
    common::queries::check(if cfg!(windows) { "win32" } else { "posix" });
}
