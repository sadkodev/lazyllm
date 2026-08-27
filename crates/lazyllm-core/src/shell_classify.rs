use crate::shell_lex::tokenize_argv;

#[must_use]
pub fn is_shell_command(token: &str) -> bool {
    matches!(token, "sh" | "bash" | "zsh" | "dash" | "ksh" | "csh" | "tcsh" | "fish" | "cmd" | "powershell" | "pwsh")
}

#[must_use]
pub fn is_delegating_command(token: &str) -> bool {
    matches!(token, "env" | "xargs" | "nice" | "stdbuf" | "unbuffer" | "nohup" | "timeout" | "time")
}

#[must_use]
pub fn is_privilege_prefix(token: &str) -> bool {
    matches!(token, "sudo" | "doas" | "su")
}

#[must_use]
pub fn command_hides_base_token(token: &str) -> bool {
    is_shell_command(token) || is_delegating_command(token) || is_privilege_prefix(token)
}

#[must_use]
pub fn command_requires_literal_pattern(token: &str) -> bool {
    command_hides_base_token(token)
}

fn skip_whitespace(command: &str, mut cursor: usize) -> usize {
    let bytes = command.as_bytes();
    while cursor < bytes.len() && matches!(bytes[cursor], b' ' | b'\t' | b'\r' | b'\n') {
        cursor += 1;
    }
    cursor
}

#[must_use]
pub fn base_command_token(command: &str) -> Option<String> {
    if command.contains('\n') { return None; }
    let cursor = skip_whitespace(command, 0);
    let rest = &command[cursor..];
    if rest.is_empty() { return None; }
    let argv = tokenize_argv(rest).ok()?;
    if argv.tokens.is_empty() { return None; }

    let mut tokens = argv.tokens.as_slice();
    while !tokens.is_empty() && is_safe_env_assignment(&tokens[0].value) {
        tokens = &tokens[1..];
    }
    if tokens.is_empty() { return None; }

    let first = &tokens[0].value;
    if first == "env" {
        let mut idx = 1;
        let mut saw_assignment = false;
        while idx < tokens.len() && is_safe_env_assignment(&tokens[idx].value) {
            saw_assignment = true;
            idx += 1;
        }
        if !saw_assignment || idx >= tokens.len() { return None; }
        tokens = &tokens[idx..];
    }
    if tokens.is_empty() { return None; }

    let first = &tokens[0].value;
    if first == "nice" {
        let mut idx = 1;
        if idx < tokens.len() {
            let arg = &tokens[idx].value;
            if arg == "-n" || arg == "--adjustment" {
                if idx + 1 >= tokens.len() { return None; }
                idx += 2;
            } else if arg.starts_with("--adjustment=") {
                idx += 1;
            } else if arg.len() > 1 && arg.starts_with('-') {
                idx += 1;
            }
        }
        if idx >= tokens.len() { return None; }
        tokens = &tokens[idx..];
    }
    if tokens.is_empty() { return None; }

    let first = &tokens[0].value;
    if first == "stdbuf" || first == "unbuffer" || first == "nohup" || first == "time" {
        if tokens.len() < 2 { return None; }
        tokens = &tokens[1..];
    } else if first == "timeout" {
        let mut idx = 1;
        while idx < tokens.len() {
            let arg = &tokens[idx].value;
            if !arg.starts_with('-') || arg == "-" { break; }
            if arg == "--foreground" || arg == "--preserve-status" || arg == "--verbose" || arg == "-v" {
                idx += 1;
                continue;
            }
            if arg == "-k" || arg == "--kill-after" || arg == "-s" || arg == "--signal" {
                idx += 2;
                continue;
            }
            if arg.starts_with("--kill-after=") || arg.starts_with("--signal=") {
                idx += 1;
                continue;
            }
            return None;
        }
        if idx >= tokens.len() { return None; }
        idx += 1;
        if idx >= tokens.len() { return None; }
        tokens = &tokens[idx..];
    }
    if tokens.is_empty() { return None; }

    if tokens[0].quoted { return None; }
    if is_shell_command(&tokens[0].value) || is_privilege_prefix(&tokens[0].value) { return None; }

    Some(tokens[0].value.clone())
}

fn is_safe_env_assignment(token: &str) -> bool {
    if let Some(eq) = token.find('=') {
        if eq == 0 { return false; }
        is_safe_env_name(&token[..eq])
    } else {
        false
    }
}

fn is_safe_env_name(name: &str) -> bool {
    matches!(name, "CI" | "NODE_ENV" | "BUN_ENV" | "DENO_ENV" |
        "PYTHONUNBUFFERED" | "PYTHONWARNINGS" | "RUST_LOG" | "RUST_BACKTRACE" |
        "TERM" | "COLORTERM" | "NO_COLOR" | "FORCE_COLOR" | "CLICOLOR" |
        "CLICOLOR_FORCE" | "LANG" | "LC_ALL" | "LC_CTYPE" | "LC_MESSAGES" |
        "TZ" | "CC" | "CXX" | "AR" | "AS" | "LD" | "CFLAGS" | "CXXFLAGS" |
        "CPPFLAGS" | "LDFLAGS" | "MAKEFLAGS" | "CMAKE_BUILD_TYPE")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_shell_command() {
        assert!(is_shell_command("bash"));
        assert!(is_shell_command("sh"));
        assert!(!is_shell_command("grep"));
    }

    #[test]
    fn test_is_delegating_command() {
        assert!(is_delegating_command("env"));
        assert!(is_delegating_command("timeout"));
        assert!(!is_delegating_command("find"));
    }

    #[test]
    fn test_is_privilege_prefix() {
        assert!(is_privilege_prefix("sudo"));
        assert!(is_privilege_prefix("doas"));
        assert!(!is_privilege_prefix("cargo"));
    }

    #[test]
    fn test_base_command_token_simple() {
        assert_eq!(base_command_token("grep pattern file"), Some("grep".to_string()));
        assert_eq!(base_command_token("  ls -la"), Some("ls".to_string()));
    }

    #[test]
    fn test_base_command_token_env_wrapper() {
        assert_eq!(base_command_token("env NODE_ENV=prod node -v"), Some("node".to_string()));
    }

    #[test]
    fn test_base_command_token_timeout() {
        assert_eq!(base_command_token("timeout 10s grep x file"), Some("grep".to_string()));
    }

    #[test]
    fn test_base_command_token_shell_rejected() {
        assert_eq!(base_command_token("bash -c 'rm -rf /'"), None);
        assert_eq!(base_command_token("sudo rm -rf /"), None);
    }

    #[test]
    fn test_base_command_token_quoted_rejected() {
        assert_eq!(base_command_token("'grep' pattern"), None);
    }
}
