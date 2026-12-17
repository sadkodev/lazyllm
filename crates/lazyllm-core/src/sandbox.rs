use crate::security::SecurityError;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub struct Sandbox;

impl Sandbox {
    /// Resolves a path and ensures it stays within the project root.
    ///
    /// Returns the absolute, symlink-resolved path if safe, or a
    /// `SecurityError` if it escapes the root. Works for paths that do not
    /// exist yet (e.g. a file about to be written):
    ///
    /// 1. `.` and `..` are resolved lexically, so `new/../../x` cannot slip
    ///    past a prefix check the way an unnormalized path would.
    /// 2. The deepest ancestor that exists is canonicalized, so a symlink
    ///    inside the project that points outside it is caught.
    /// 3. The returned path is exactly the one that was checked: callers must
    ///    use it (not the raw input) for the actual I/O.
    pub fn resolve_safe_path(root: &Path, input_path: &str) -> Result<PathBuf, SecurityError> {
        let canonical_root = root
            .canonicalize()
            .map_err(|e| SecurityError::Io(format!("Root path error: {e}")))?;

        let traversal = || {
            SecurityError::PathTraversal(input_path.to_string(), root.display().to_string())
        };

        let input = Path::new(input_path);
        let joined = if input.is_absolute() && !Self::looks_project_relative(input, &canonical_root) {
            input.to_path_buf()
        } else if input.is_absolute() {
            // `/greet.py`, `/src/app.py`: models often write project paths
            // with a leading slash. Read them relative to the root.
            canonical_root.join(input.strip_prefix("/").unwrap_or(input))
        } else {
            canonical_root.join(input)
        };

        // 1. Lexical normalization of `.` and `..`.
        let mut normalized = PathBuf::new();
        for component in joined.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => {
                    if !normalized.pop() {
                        return Err(traversal());
                    }
                }
                other => normalized.push(other.as_os_str()),
            }
        }

        // 2. Canonicalize the deepest existing ancestor (resolves symlinks),
        //    then re-attach the components that do not exist yet.
        let mut existing = normalized.clone();
        let mut missing: Vec<OsString> = Vec::new();
        while !existing.exists() {
            match existing.file_name() {
                Some(name) => {
                    missing.push(name.to_os_string());
                    existing.pop();
                }
                None => return Err(traversal()),
            }
        }
        let mut resolved = existing
            .canonicalize()
            .map_err(|e| SecurityError::Io(format!("Target path error: {e}")))?;
        for name in missing.iter().rev() {
            resolved.push(name);
        }

        // 3. Containment check on the real path.
        if resolved.starts_with(&canonical_root) {
            Ok(resolved)
        } else {
            Err(traversal())
        }
    }

    /// An absolute path outside the root whose first component does not
    /// exist at `/` (`/greet.py`, `/src/x`) can only mean a project path.
    /// Real system paths (`/etc/passwd`, `/tmp/x`) stay absolute and are
    /// rejected by the containment check.
    fn looks_project_relative(input: &Path, canonical_root: &Path) -> bool {
        if input.starts_with(canonical_root) {
            return false;
        }
        let mut components = input.components();
        if components.next() != Some(Component::RootDir) {
            return false;
        }
        match components.next() {
            Some(Component::Normal(first)) => !Path::new("/").join(first).exists(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn leading_slash_project_paths_resolve_inside_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let got = super::Sandbox::resolve_safe_path(&root, "/greet_lazyllm_test.py").unwrap();
        assert_eq!(got, root.join("greet_lazyllm_test.py"));
        let got = super::Sandbox::resolve_safe_path(&root, "/srcx_lazyllm/app.py").unwrap();
        assert_eq!(got, root.join("srcx_lazyllm/app.py"));
        // Real system locations stay outside and are refused.
        assert!(super::Sandbox::resolve_safe_path(&root, "/etc/passwd").is_err());
        assert!(super::Sandbox::resolve_safe_path(&root, "/tmp/out.txt").is_err());
    }
    use super::*;
    use tempfile::tempdir;

    fn is_traversal(r: &Result<PathBuf, SecurityError>) -> bool {
        matches!(r, Err(SecurityError::PathTraversal(_, _)))
    }

    #[test]
    fn test_path_sandbox() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();

        // Safe path (does not exist yet)
        let safe = Sandbox::resolve_safe_path(&root, "src/main.rs").unwrap();
        assert_eq!(safe, root.join("src/main.rs"));

        // Unsafe path (Path Traversal)
        let result = Sandbox::resolve_safe_path(&root, "../../../etc/passwd");
        assert!(is_traversal(&result));
    }

    #[test]
    fn rejects_dotdot_through_nonexistent_dir() {
        // Regression: `nope/../../x` used to pass because the path did not
        // exist and `Path::starts_with` compares components literally.
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        assert!(is_traversal(&Sandbox::resolve_safe_path(&root, "nope/../../escape.txt")));
        assert!(is_traversal(&Sandbox::resolve_safe_path(&root, "a/b/../../../escape.txt")));
    }

    #[test]
    fn allows_dotdot_that_stays_inside() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let p = Sandbox::resolve_safe_path(&root, "a/b/../c.txt").unwrap();
        assert_eq!(p, root.join("a/c.txt"));
        let p = Sandbox::resolve_safe_path(&root, "./x/./y.txt").unwrap();
        assert_eq!(p, root.join("x/y.txt"));
    }

    #[test]
    fn rejects_absolute_path_outside_root() {
        let dir = tempdir().unwrap();
        assert!(is_traversal(&Sandbox::resolve_safe_path(dir.path(), "/etc/passwd")));
    }

    #[test]
    fn allows_absolute_path_inside_root() {
        let dir = tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let target = root.join("inside.txt");
        let p = Sandbox::resolve_safe_path(&root, target.to_str().unwrap()).unwrap();
        assert_eq!(p, target);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escaping_root() {
        let outside = tempdir().unwrap();
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();
        // Existing symlinked dir, new file under it
        assert!(is_traversal(&Sandbox::resolve_safe_path(root, "link/new.txt")));
    }
}
