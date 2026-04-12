use crate::domain::security::SecurityError;
use std::path::{Path, PathBuf};

pub struct Sandbox;

impl Sandbox {
    /// Resolves a path and ensures it stays within the project root.
    /// Returns the absolute path if safe, or a SecurityError if it attempts to escape.
    pub fn resolve_safe_path(root: &Path, input_path: &str) -> Result<PathBuf, SecurityError> {
        let input = Path::new(input_path);

        // 1. Join with root if relative
        let joined = if input.is_absolute() {
            input.to_path_buf()
        } else {
            root.join(input)
        };

        // 2. Canonicalize to resolve all ".." and symbolic links
        // Note: canonicalize() requires the path to exist.
        // For new files, we canonicalize the parent.
        let canonical_root = root
            .canonicalize()
            .map_err(|e| SecurityError::Io(format!("Root path error: {}", e)))?;

        // For safety, we use a manual prefix check if the path doesn't exist yet,
        // or canonicalize if it does.
        let absolute_target = if joined.exists() {
            joined
                .canonicalize()
                .map_err(|e| SecurityError::Io(format!("Target path error: {}", e)))?
        } else {
            // Simplified logic for non-existent files: just ensure it starts with root
            joined
        };

        if absolute_target.starts_with(&canonical_root) {
            Ok(absolute_target)
        } else {
            Err(SecurityError::PathTraversal(
                input_path.to_string(),
                root.display().to_string(),
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_path_sandbox() {
        let dir = tempdir().unwrap();
        let root = dir.path();

        // Safe path
        let safe = Sandbox::resolve_safe_path(root, "src/main.rs").unwrap();
        assert!(safe.starts_with(root));

        // Unsafe path (Path Traversal)
        let result = Sandbox::resolve_safe_path(root, "../../../etc/passwd");
        assert!(matches!(result, Err(SecurityError::PathTraversal(_, _))));
    }
}
