//! The repositories against the TypeScript's answers for the other kind of system: on Windows the
//! queries of a system whose folders are joined with "/", elsewhere those of Windows. In a test
//! binary of its own, because the separator is set for the whole process.

mod common;

#[test]
fn every_repository_function_answers_as_on_the_other_kind_of_system() {
    let (sep, variant) = if cfg!(windows) { ('/', "posix") } else { ('\\', "win32") };
    ppo_database::repositories::file_repository::override_path_sep(Some(sep));
    common::queries::check(variant);
}
