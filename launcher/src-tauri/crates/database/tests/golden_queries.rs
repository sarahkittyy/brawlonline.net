//! The repositories against the recorded statements and answers (tests/golden/queries.*.json.gz),
//! with this system's folder separator. golden_queries_other_sep.rs has the other system's.

mod common;

#[test]
fn every_repository_function_compiles_and_answers_as_recorded() {
    common::queries::check(if cfg!(windows) { "win32" } else { "posix" });
}
