//! Domain model of Scopeboard.
//!
//! The always-available modules (`ids`, `model`, `markdown`, `remote`) compile
//! to WebAssembly and are shared with the browser. The `files` feature adds the
//! parsers, writers and merge logic for the planning repository.

pub mod ids;
pub mod markdown;
pub mod model;
pub mod remote;

#[cfg(feature = "files")]
pub mod board;
#[cfg(feature = "files")]
pub mod card;
#[cfg(feature = "files")]
pub mod import;
#[cfg(feature = "files")]
pub mod merge;
#[cfg(feature = "files")]
pub mod sections;

/// Root directory of all projects inside the planning repository.
pub const PROJECTS_DIR: &str = "projekte";
/// Scope document of a project.
pub const SCOPE_FILE: &str = "SCOPE.md";
/// Board configuration of a project.
pub const BOARD_FILE: &str = "board.yml";
/// Directory of the card files of a project.
pub const TASKS_DIR: &str = "tasks";

/// Path of a project directory relative to the repository root.
pub fn project_dir(slug: &str) -> String {
    format!("{PROJECTS_DIR}/{slug}")
}

/// Path of a card file relative to the repository root.
pub fn card_path(slug: &str, card_id: &str) -> String {
    format!("{PROJECTS_DIR}/{slug}/{TASKS_DIR}/{card_id}.md")
}

/// Git blob id of a file content, as `git hash-object` computes it.
#[cfg(feature = "files")]
pub fn blob_id(content: &[u8]) -> String {
    use sha1::{Digest, Sha1};
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", content.len()).as_bytes());
    hasher.update(content);
    hex::encode(hasher.finalize())
}

#[cfg(all(test, feature = "files"))]
mod tests {
    use super::*;

    #[test]
    fn blob_id_matches_git() {
        // `printf 'hello\n' | git hash-object --stdin`
        assert_eq!(blob_id(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        // Empty blob.
        assert_eq!(blob_id(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    }

    #[test]
    fn paths() {
        assert_eq!(card_path("x", "X-014"), "projekte/x/tasks/X-014.md");
        assert_eq!(project_dir("abc"), "projekte/abc");
    }
}
