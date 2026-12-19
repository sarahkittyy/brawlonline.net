//! The statements of the replay database's tables, one file per table.
//!
//! Every function takes the connection it runs on (the database's or a transaction's) and runs at
//! once: give it the connection that [`crate::Database::call`] or [`crate::Database::transaction`]
//! hands to its closure.

pub mod file_repository;
pub mod game_repository;
pub mod player_repository;

pub use file_repository::{in_folder_tree, DeleteResult, FileIdAndName, FileRepository, FileToSync};
pub use game_repository::{
    ContinuationValue, Direction, FolderAndName, GameAndFileRecord, GameRepository, OrderBy, OrderField, SearchGamesOptions,
    VersionCount,
};
pub use player_repository::{PlayerRepository, ReplayPlayerRecord};
