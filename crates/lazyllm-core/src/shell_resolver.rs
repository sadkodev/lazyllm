use crate::shell_lex::{unsafe_compound_indicator, redirection_kind, tokenize_argv};

fn needs_shell(command: &str) -> bool {
    if unsafe_compound_indicator(command) { return true; }
    // Check for pipes (|) and redirections (<, >) via tokenizer
    if let Ok(argv) = tokenize_argv(command) {
        for token in &argv.tokens {
            if !token.quoted {
                if token.value == "|" { return true; }
                if redirection_kind(&token.value).is_some() { return true; }
                // Unquoted globs and `~` only expand through a shell; in exec
                // form `crates/*/Cargo.toml` reached grep literally.
                if token.value.contains(['*', '?', '[']) || token.value.starts_with('~') { return true; }
            }
        }
    }
    false
}

#[derive(Debug, Clone)]
pub enum ResolveError {
    EmptyCommand,
    ShellMetacharInExec,
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::EmptyCommand => write!(f, "empty command"),
            ResolveError::ShellMetacharInExec => write!(f, "shell metacharacters require sh -c"),
        }
    }
}

impl std::error::Error for ResolveError {}

#[derive(Debug, Clone)]
pub struct Invocation {
    pub argv: Vec<String>,
    pub stdin_script: Option<String>,
    pub use_shell: bool,
}

pub fn resolve(command: &str) -> Result<Invocation, ResolveError> {
    let trimmed = command.trim();
    if trimmed.is_empty() { return Err(ResolveError::EmptyCommand); }

    let needs_shell = needs_shell(trimmed);

    if needs_shell {
        Ok(Invocation {
            argv: vec!["sh".to_string(), "-c".to_string(), trimmed.to_string()],
            stdin_script: None,
            use_shell: true,
        })
    } else {
        let parts = shlex::split(trimmed)
            .ok_or(ResolveError::EmptyCommand)?;
        if parts.is_empty() { return Err(ResolveError::EmptyCommand); }

        Ok(Invocation {
            argv: parts,
            stdin_script: None,
            use_shell: false,
        })
    }
}

pub fn resolve_with_stdin(command: &str, stdin_data: &str) -> Result<Invocation, ResolveError> {
    let trimmed = command.trim();
    if trimmed.is_empty() { return Err(ResolveError::EmptyCommand); }

    let needs_shell = needs_shell(trimmed);

    if needs_shell {
        Ok(Invocation {
            argv: vec!["sh".to_string(), "-c".to_string(), trimmed.to_string()],
            stdin_script: Some(stdin_data.to_string()),
            use_shell: true,
        })
    } else {
        let parts = shlex::split(trimmed)
            .ok_or(ResolveError::EmptyCommand)?;
        if parts.is_empty() { return Err(ResolveError::EmptyCommand); }

        Ok(Invocation {
            argv: parts,
            stdin_script: Some(stdin_data.to_string()),
            use_shell: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_simple_command() {
        let inv = resolve("ls -la").unwrap();
        assert!(!inv.use_shell);
        assert_eq!(inv.argv, vec!["ls", "-la"]);
        assert!(inv.stdin_script.is_none());
    }

    #[test]
    fn test_resolve_pipe() {
        let inv = resolve("find . -name '*.rs' | wc -l").unwrap();
        assert!(inv.use_shell);
        assert_eq!(inv.argv[0], "sh");
        assert_eq!(inv.argv[1], "-c");
        assert!(inv.argv[2].contains('|'));
    }

    #[test]
    fn test_resolve_and_operator() {
        let inv = resolve("cd src && ls").unwrap();
        assert!(inv.use_shell);
    }

    #[test]
    fn test_resolve_redirect() {
        let inv = resolve("echo hello > file.txt").unwrap();
        assert!(inv.use_shell);
    }

    #[test]
    fn test_resolve_with_stdin() {
        let inv = resolve_with_stdin("sed 's/a/b/'", "hello world").unwrap();
        assert!(inv.stdin_script.is_some());
        assert_eq!(inv.stdin_script.as_ref().unwrap(), "hello world");
    }

    #[test]
    fn test_resolve_empty() {
        assert!(matches!(resolve(""), Err(ResolveError::EmptyCommand)));
        assert!(matches!(resolve("   "), Err(ResolveError::EmptyCommand)));
    }

    #[test]
    fn test_resolve_quoted_pipe() {
        let inv = resolve("grep 'a|b' file").unwrap();
        assert!(!inv.use_shell);
    }

    #[test]
    fn unquoted_globs_go_through_the_shell() {
        assert!(resolve("grep -n name crates/*/Cargo.toml").unwrap().use_shell);
        assert!(resolve("ls ~/notes").unwrap().use_shell);
        // Quoted patterns are arguments, not globs.
        assert!(!resolve("find . -name '*.rs'").unwrap().use_shell);
        assert!(!resolve("grep -rn \"a.*b\" src").unwrap().use_shell);
    }
}
