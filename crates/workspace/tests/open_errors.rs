//! Ошибки открытия корня workspace.

use codeview_persistence::AppDirectories;
use codeview_workspace::{WorkspaceCoordinator, WorkspaceError};
use tempfile::TempDir;

#[test]
fn open_rejects_a_file_instead_of_a_directory() -> Result<(), Box<dyn std::error::Error>> {
    let temp = TempDir::new()?;
    let root = temp.path().join("not-a-directory");
    std::fs::write(&root, b"content")?;
    let directories =
        AppDirectories::from_roots(&temp.path().join("support"), &temp.path().join("cache"));
    let runtime = tokio::runtime::Runtime::new()?;

    let result = runtime.block_on(WorkspaceCoordinator::open(&root, &directories));

    assert!(matches!(result, Err(WorkspaceError::Source(_))));
    Ok(())
}
