use crate::shell_lex::{tokenize_argv, ArgvToken, redirection_kind};

pub const MAX_COMMAND_BYTES: usize = 8 * 1024;
pub const MAX_LS_OPERANDS: usize = 64;
pub const MAX_GIT_PATHSPECS: usize = 64;
pub const MAX_LINE_COUNT: usize = 10_000;
pub const MAX_GIT_LOG_COUNT: usize = 1_000;
pub const MAX_DIRECT_PIPELINE_STAGES: usize = 8;

#[must_use]
pub fn known_reversible_auto_command(command: &str, background: bool) -> bool {
    if background { return false; }
    let trimmed = command.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_COMMAND_BYTES { return false; }
    if trimmed.contains('\n') || trimmed.contains('\r') { return false; }

    let argv = match tokenize_argv(trimmed) {
        Ok(a) => a,
        Err(_) => return false,
    };
    if argv.tokens.is_empty() { return false; }

    let mut stage_start = 0usize;
    let mut index = 0usize;
    while index <= argv.tokens.len() {
        let at_end = index == argv.tokens.len();
        if !at_end && argv.tokens[index].value != "&&" {
            if is_unsupported_auto_control_operator(&argv.tokens[index]) { return false; }
            index += 1;
            continue;
        }
        if !reversible_auto_stage(&argv.tokens[stage_start..index]) { return false; }
        stage_start = index + 1;
        index += 1;
    }
    true
}

fn is_unsupported_auto_operator(token: &ArgvToken) -> bool {
    is_unsupported_auto_control_operator(token)
        || (!token.quoted && redirection_kind(&token.value).is_some())
}

fn is_unsupported_auto_control_operator(token: &ArgvToken) -> bool {
    if token.quoted { return false; }
    if token.value == "&&" { return false; }
    matches!(token.value.as_str(), "|" | "||" | "&" | ";" | "(" | ")" | "{" | "}")
}

fn token_has_dynamic_shell_syntax(raw: &str) -> bool {
    for ch in raw.bytes() {
        match ch {
            b'$' | b'`' | b'*' | b'?' | b'[' | b'~' | b'\n' | b'\r' | b';' | b'(' | b')' | b'{' | b'}' => return true,
            _ => {}
        }
    }
    false
}

fn is_version_flag(value: &str) -> bool {
    value == "-v" || value == "--version"
}

fn all_operands(tokens: &[ArgvToken]) -> bool {
    tokens.iter().all(|t| !t.value.is_empty() && !t.value.starts_with('-'))
}

fn reversible_auto_stage(raw_tokens: &[ArgvToken]) -> bool {
    let mut tokens = raw_tokens;

    if tokens.len() >= 3
        && !tokens[tokens.len() - 3].quoted
        && !tokens[tokens.len() - 2].quoted
        && !tokens[tokens.len() - 1].quoted
        && tokens[tokens.len() - 3].value == "2"
        && tokens[tokens.len() - 2].value == ">&"
        && tokens[tokens.len() - 1].value == "1"
    {
        tokens = &tokens[..tokens.len() - 3];
    }
    if tokens.is_empty() { return false; }
    for token in tokens {
        if is_unsupported_auto_operator(token) || token_has_dynamic_shell_syntax(&token.raw) {
            return false;
        }
    }

    let executable = &tokens[0].value;
    let words = &tokens[1..];

    if executable == "node" {
        return words.len() == 1 && is_version_flag(&words[0].value);
    }
    if executable == "which" {
        return !words.is_empty() && all_operands(words);
    }
    if executable == "git" { return reversible_git(words); }
    if executable == "npm" { return reversible_npm(words); }
    if executable == "bun" || executable == "pnpm" || executable == "yarn" {
        return reversible_package_runner(words);
    }
    if executable == "zig" {
        return !words.is_empty() && words[0].value == "build";
    }
    if executable == "cargo" {
        return !words.is_empty() && matches!(words[0].value.as_str(), "build" | "test" | "check" | "clippy");
    }
    false
}

fn reversible_git(words: &[ArgvToken]) -> bool {
    if words.is_empty() { return false; }
    let subcommand = &words[0].value;
    if subcommand == "status" { return true; }
    if subcommand == "remote" {
        return words.len() == 2 && words[1].value == "-v";
    }
    if subcommand == "worktree" {
        return words.len() >= 2 && words[1].value == "list";
    }
    if subcommand == "fetch" {
        for word in &words[1..] {
            if word.value == "--prune" || word.value == "-p" || word.value == "--prune-tags" {
                return false;
            }
        }
        return true;
    }
    false
}

fn reversible_npm(words: &[ArgvToken]) -> bool {
    if words.len() == 1 && is_version_flag(&words[0].value) { return true; }
    if words.is_empty() { return false; }
    let subcommand = &words[0].value;
    if matches!(subcommand.as_str(), "install" | "i" | "ci" | "test") {
        return !has_global_package_flag(&words[1..]);
    }
    subcommand == "run" && words.len() >= 2
}

fn reversible_package_runner(words: &[ArgvToken]) -> bool {
    if words.len() == 1 && is_version_flag(&words[0].value) { return true; }
    if words.is_empty() { return false; }
    let subcommand = &words[0].value;
    if matches!(subcommand.as_str(), "install" | "test") {
        return !has_global_package_flag(&words[1..]);
    }
    subcommand == "run" && words.len() >= 2
}

fn has_global_package_flag(words: &[ArgvToken]) -> bool {
    words.iter().any(|w| {
        w.value == "-g" || w.value == "--global" || w.value == "--location"
        || w.value == "--location=global" || w.value == "--prefix"
        || w.value.starts_with("--prefix=")
    })
}

#[must_use]
pub fn is_pipe_allowed(executable: &str) -> bool {
    matches!(executable,
        "find" | "grep" | "rg" | "fd" | "sed" | "awk" | "cut" | "wc" |
        "sort" | "uniq" | "tr" | "head" | "tail" | "tee" | "less" | "more" |
        "xargs" | "cat" | "strings" | "xxd" | "hexdump" | "file" |
        "ls" | "tree" | "git" | "diff" | "comm" | "join" | "paste" |
        "column" | "rev" | "fold" | "fmt" | "pr" | "nl" | "od" |
        "basename" | "dirname" | "realpath" | "readlink" | "stat" |
        "du" | "df" | "sum" | "cksum" | "md5sum" | "sha256sum" |
        "date" | "cal" | "uptime" | "who" | "w" | "id" | "env" |
        "printenv" | "pwd" | "echo" | "printf" | "true" | "false" |
        "test" | "[" | "seq" | "shuf" | "rand" | "factor" |
        "cargo" | "rustc" | "npm" | "npx" | "node" | "deno" |
        "bun" | "pnpm" | "yarn" | "zig" | "python" | "python3" |
        "pip" | "pip3" | "go" | "java" | "javac" | "gradle" |
        "mvn" | "make" | "cmake" | "ninja"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reversible_commands() {
        assert!(known_reversible_auto_command("node -v", false));
        assert!(known_reversible_auto_command("node -v && npm -v", false));
        assert!(known_reversible_auto_command("git status --short --branch", false));
        assert!(known_reversible_auto_command("git remote -v", false));
        assert!(known_reversible_auto_command("git worktree list --porcelain", false));
        assert!(known_reversible_auto_command("git fetch origin main", false));
        assert!(known_reversible_auto_command("npm install 2>&1", false));
        assert!(known_reversible_auto_command("npm run dev", false));
        assert!(known_reversible_auto_command("zig build test", false));
        assert!(known_reversible_auto_command("bun test", false));
        assert!(known_reversible_auto_command("cargo build", false));
        assert!(known_reversible_auto_command("cargo test", false));
        assert!(known_reversible_auto_command("cargo clippy", false));
    }

    #[test]
    fn test_non_reversible_commands() {
        assert!(!known_reversible_auto_command("rm -rf .", false));
        assert!(!known_reversible_auto_command("git rm -r netlify", false));
        assert!(!known_reversible_auto_command("git push origin HEAD", false));
        assert!(!known_reversible_auto_command("cat ~/.ssh/id_rsa", false));
        assert!(!known_reversible_auto_command("sh -c 'npm install'", false));
        assert!(!known_reversible_auto_command("npm install --prefix=/tmp/global", false));
        assert!(!known_reversible_auto_command("npm install --location global", false));
        assert!(!known_reversible_auto_command("git fetch --prune origin", false));
        assert!(!known_reversible_auto_command("npm run dev", true));
        assert!(!known_reversible_auto_command("find . -delete", false));
    }

    #[test]
    fn test_pipe_allowed() {
        assert!(is_pipe_allowed("find"));
        assert!(is_pipe_allowed("grep"));
        assert!(is_pipe_allowed("rg"));
        assert!(is_pipe_allowed("sed"));
        assert!(is_pipe_allowed("fd"));
        assert!(!is_pipe_allowed("rm"));
        assert!(!is_pipe_allowed("sudo"));
        assert!(!is_pipe_allowed("curl"));
    }
}

/// Commands that only read the workspace, so they can run concurrently with
/// other reads. Conservative: anything not recognised is treated as mutating.
const READ_ONLY_COMMANDS: &[&str] = &[
    "ls", "cat", "head", "tail", "grep", "rg", "ag", "find", "fd", "wc", "tree", "pwd", "echo",
    "which", "file", "stat", "du", "df", "sort", "uniq", "cut", "tr", "jq", "less", "more",
    "basename", "dirname", "realpath", "readlink", "diff", "cmp", "md5sum", "sha256sum", "date",
    "whoami", "uname", "sed", "awk", "nl", "column", "printf", "true",
    // Only changes the directory of the following stages.
    "cd",
];
const READ_ONLY_GIT: &[&str] = &[
    "status", "log", "diff", "show", "ls-files", "grep", "blame", "rev-parse", "describe",
    "shortlog", "cat-file", "ls-tree", "remote",
];

/// True when every stage of `command` is a known read-only command (no output
/// redirection, no command substitution, no in-place edits).
#[must_use]
pub fn is_read_only_command(command: &str) -> bool {
    let cmd = command.trim();
    if cmd.is_empty() || cmd.len() > MAX_COMMAND_BYTES {
        return false;
    }
    // Discarding output (`2>/dev/null`, `2>&1`) is harmless and very common.
    let stripped = strip_harmless_redirections(cmd);
    let cmd = stripped.as_str();
    // Redirection, substitution, subshells and backgrounding can all mutate.
    let Some(stages) = split_stages(cmd) else { return false };
    !stages.is_empty() && stages.iter().all(|words| read_only_stage(words))
}

/// Splits a command into pipeline stages of words, honouring quotes.
/// Returns `None` for constructs that can run or write anything: output
/// redirection, command substitution (also inside double quotes), subshells,
/// newlines.
fn split_stages(cmd: &str) -> Option<Vec<Vec<String>>> {
    let mut stages: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    let end_word = |word: &mut String, in_word: &mut bool, words: &mut Vec<String>| {
        if *in_word {
            words.push(std::mem::take(word));
            *in_word = false;
        }
    };
    while let Some(c) = chars.next() {
        match quote {
            Some('\'') => {
                if c == '\'' { quote = None } else { word.push(c) }
            }
            Some(_) => match c {
                '"' => quote = None,
                '`' => return None,
                '$' if chars.peek() == Some(&'(') => return None,
                '\\' => {
                    word.push(c);
                    if let Some(n) = chars.next() { word.push(n) }
                }
                _ => word.push(c),
            },
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    in_word = true;
                }
                '\\' => {
                    if let Some(n) = chars.next() { word.push(n) }
                    in_word = true;
                }
                '`' | '>' | '(' | ')' | '\n' => return None,
                '$' if chars.peek() == Some(&'(') => return None,
                '|' | ';' | '&' => {
                    end_word(&mut word, &mut in_word, &mut words);
                    if !words.is_empty() {
                        stages.push(std::mem::take(&mut words));
                    }
                }
                ' ' | '\t' => end_word(&mut word, &mut in_word, &mut words),
                _ => {
                    word.push(c);
                    in_word = true;
                }
            },
        }
    }
    if quote.is_some() {
        return None;
    }
    end_word(&mut word, &mut in_word, &mut words);
    if !words.is_empty() {
        stages.push(words);
    }
    Some(stages)
}

fn strip_harmless_redirections(cmd: &str) -> String {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:^|\s)(?:[012]|&)?>>?\s*(?:/dev/null|&[12])(?:\s|$)").expect("valid regex")
    });
    let mut out = cmd.to_string();
    // Replace repeatedly: adjacent matches share the separating space.
    while let Some(m) = RE.find(&out) {
        out.replace_range(m.range(), " ");
    }
    out
}

fn read_only_stage(words: &[String]) -> bool {
    let Some(exe) = words.first().map(String::as_str) else { return false };
    let args = &words[1..];
    if exe == "xargs" {
        // `xargs [opts] cmd args`: read-only when `cmd` is.
        const WITH_VALUE: &[&str] = &["-I", "-n", "-L", "-P", "-d", "-E", "-s", "-a"];
        let mut i = 0;
        while i < args.len() && args[i].starts_with('-') {
            i += if WITH_VALUE.contains(&args[i].as_str()) { 2 } else { 1 };
        }
        return i < args.len() && read_only_stage(&args[i..]);
    }
    if exe.contains('=') || !READ_ONLY_COMMANDS.contains(&exe) && exe != "git" {
        return false;
    }
    match exe {
        "git" => args.first().is_some_and(|sub| READ_ONLY_GIT.contains(&sub.as_str())),
        "sed" => !args.iter().any(|a| a.starts_with("-i") || a == "--in-place" || a.contains("w ") && !a.starts_with('-')),
        "awk" => !args.iter().any(|a| a.contains("system") || a.contains('>') || a.contains('|') || a.contains("getline")),
        "find" => !args.iter().any(|a| matches!(a.as_str(), "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir" | "-fprint" | "-fprintf" | "-fls")),
        "sort" => !args.iter().any(|a| a.starts_with("-o") || a == "--output"),
        _ => true,
    }
}

#[cfg(test)]
mod read_only_tests {
    use super::is_read_only_command;

    #[test]
    fn recognises_read_only_commands() {
        for cmd in ["ls -la", "grep -rn foo src | head -20", "git status", "git log --oneline -5", "find . -name '*.rs'", "cat a.txt && wc -l a.txt", "sed -n 1,20p x.rs", "tree -L 2",
            // What models actually send: cd into the repo, then look around.
            "cd /repo && ls && echo \"---\" && ls crates 2>/dev/null && ls docs | head -50",
            "cd /repo && grep -rn \"Summary produced empty content\" --include=*.rs . | head -20"] {
            assert!(is_read_only_command(cmd), "{cmd}");
        }
    }

    #[test]
    fn rejects_mutating_or_unknown_commands() {
        for cmd in ["cargo build", "rm -rf x", "echo hi > f", "sed -i s/a/b/ f", "find . -delete", "git commit -m x", "git checkout .", "ls $(rm x)", "npm install", "make", "FOO=1 ls", "sort -o out in", "touch a", "", "cd /repo && rm -rf x", "cd /repo && make"] {
            assert!(!is_read_only_command(cmd), "{cmd}");
        }
    }

    #[test]
    fn quotes_are_respected() {
        for cmd in [
            "tree -I 'node_modules|.git|dist|target' -L 3",
            "grep -rn \"auth\\|login\" . --include=\"*.py\"",
            "find . -type f | xargs grep -l \"login\" 2>/dev/null",
            "grep -n 'a > b' f.txt",
            "find . -name '*.py' | xargs -I {} wc -l {}",
        ] {
            assert!(is_read_only_command(cmd), "{cmd}");
        }
        for cmd in [
            "echo \"$(rm -rf x)\"",
            "echo \"`touch x`\"",
            "awk '{print > \"out\"}' f",
            "awk 'BEGIN{system(\"rm x\")}'",
            "find . | xargs rm",
            "xargs -I {}",
            "sed 'w out.txt' f",
            "echo 'unterminated",
        ] {
            assert!(!is_read_only_command(cmd), "{cmd}");
        }
    }

    #[test]
    fn discarding_output_is_still_read_only() {
        for cmd in ["ls missing 2>/dev/null", "grep -rn x . 2>&1 | head", "find . -name a 2> /dev/null", "cat a >/dev/null"] {
            assert!(is_read_only_command(cmd), "{cmd}");
        }
        for cmd in ["ls > /dev/nullx", "cat a 2>/dev/null > out.txt", "echo x >> log", "ls 2>err.txt"] {
            assert!(!is_read_only_command(cmd), "{cmd}");
        }
    }
}
