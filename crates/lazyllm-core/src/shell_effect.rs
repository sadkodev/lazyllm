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


// ---------------------------------------------------------------------------
// Read-only classifier (PLAN / EXPLORE modes, sub-agents, parallel reads).
//
// The command is split into simple commands on `|`, `&&`, `||`, `;`, `&` and
// newlines, and every one of them must be read-only. Compound syntax that
// only routes control (`for … in …; do …; done`, `if …; then …; fi`,
// `while read …`) is understood; wrappers (`timeout`, `env`, `xargs`,
// `find -exec`, `sh -c '…'`) are checked through to the command they run.
// Anything not recognised is refused, with a reason the model can act on.
// ---------------------------------------------------------------------------

/// Commands that only read. Arguments are checked further for the few that
/// have writing options (see `args_verdict`).
const READ_ONLY_COMMANDS: &[&str] = &[
    "ls", "cat", "head", "tail", "grep", "rg", "ag", "find", "fd", "wc", "tree", "pwd", "echo",
    "which", "whereis", "type", "file", "stat", "du", "df", "sort", "uniq", "cut", "tr", "jq",
    "less", "more", "basename", "dirname", "realpath", "readlink", "diff", "cmp", "comm",
    "md5sum", "sha1sum", "sha256sum", "sha512sum", "b2sum", "cksum", "date", "whoami", "id",
    "groups", "uname", "hostname", "nproc", "uptime", "free", "ps", "printenv", "locale", "arch",
    "sed", "awk", "nl", "column", "printf", "true", "false", "test", "[", "seq", "sleep", "tac",
    "rev", "paste", "fold", "fmt", "expand", "unexpand", "od", "hexdump", "strings", "tokei",
    "cloc", "scc", "bat", "eza", "exa", "read",
    // Only changes the directory of the following stages.
    "cd",
];

/// Git subcommands that never write (their writing options are refused in
/// `git_verdict`).
const SAFE_GIT: &[&str] = &[
    "status", "log", "diff", "show", "ls-files", "grep", "blame", "annotate", "rev-parse",
    "describe", "shortlog", "cat-file", "ls-tree", "rev-list", "merge-base", "name-rev",
    "show-ref", "for-each-ref", "count-objects", "whatchanged", "cherry", "range-diff",
    "check-ignore", "check-attr", "check-ref-format", "var", "help", "version", "diff-tree",
    "diff-files", "diff-index", "ls-remote", "verify-commit", "verify-tag", "show-branch",
];

/// Nested `sh -c` levels checked before giving up.
const MAX_SHELL_DEPTH: usize = 3;

/// True when every part of `command` is a known read-only command.
#[must_use]
pub fn is_read_only_command(command: &str) -> bool {
    read_only_verdict(command).is_ok()
}

/// `Ok` when every part of `command` only reads; otherwise the reason, naming
/// the offending part, phrased for the model to correct itself.
pub fn read_only_verdict(command: &str) -> Result<(), String> {
    verdict_at(command, 0)
}

fn verdict_at(command: &str, depth: usize) -> Result<(), String> {
    let cmd = command.trim();
    if cmd.is_empty() {
        return Err("the command is empty".into());
    }
    if cmd.len() > MAX_COMMAND_BYTES {
        return Err("the command is too long to check".into());
    }
    if depth > MAX_SHELL_DEPTH {
        return Err("too many nested shells".into());
    }
    // Discarding output (`2>/dev/null`, `2>&1`) is harmless and very common.
    let stripped = strip_harmless_redirections(cmd);
    let stages = split_stages(&stripped)?;
    if stages.is_empty() {
        return Err("the command is empty".into());
    }
    stages.iter().try_for_each(|words| stage_verdict(words, depth))
}

/// Splits a command into simple commands of words, honouring quotes and
/// comments. Refuses constructs that can run or write anything: output
/// redirection, command substitution (also inside double quotes), subshells,
/// here-documents.
fn split_stages(cmd: &str) -> Result<Vec<Vec<String>>, String> {
    const SUBST: &str = "`$(…)` and backticks run commands that cannot be checked; run them as separate commands";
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
                '`' => return Err(SUBST.into()),
                '$' if chars.peek() == Some(&'(') => return Err(SUBST.into()),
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
                    match chars.next() {
                        // Line continuation.
                        Some('\n') => {}
                        Some(n) => {
                            word.push(n);
                            in_word = true;
                        }
                        None => {}
                    }
                }
                '#' if !in_word => {
                    while chars.peek().is_some_and(|&n| n != '\n') {
                        chars.next();
                    }
                }
                '`' => return Err(SUBST.into()),
                '$' if chars.peek() == Some(&'(') => return Err(SUBST.into()),
                '>' => return Err("`>` writes to a file; only `>/dev/null` and `2>&1` are allowed — read the output instead of saving it".into()),
                '(' | ')' => return Err("subshells `( … )` are not supported here; chain the commands with && instead".into()),
                '<' if chars.peek() == Some(&'<') => return Err("here-documents `<<` are not supported here".into()),
                '|' | ';' | '&' | '\n' => {
                    end_word(&mut word, &mut in_word, &mut words);
                    if !words.is_empty() {
                        stages.push(std::mem::take(&mut words));
                    }
                }
                ' ' | '\t' | '\r' => end_word(&mut word, &mut in_word, &mut words),
                _ => {
                    word.push(c);
                    in_word = true;
                }
            },
        }
    }
    if quote.is_some() {
        return Err("a quote is not closed".into());
    }
    end_word(&mut word, &mut in_word, &mut words);
    if !words.is_empty() {
        stages.push(words);
    }
    Ok(stages)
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

fn shown(words: &[String]) -> String {
    let s = words.join(" ");
    if s.chars().count() > 60 {
        format!("{}…", s.chars().take(60).collect::<String>())
    } else {
        s
    }
}

fn is_var_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// One simple command, possibly wrapped in shell control keywords.
fn stage_verdict(words: &[String], depth: usize) -> Result<(), String> {
    let mut w = words;
    while let Some(first) = w.first() {
        match first.as_str() {
            "do" | "then" | "else" | "elif" | "if" | "while" | "until" | "!" | "{" => w = &w[1..],
            _ => break,
        }
    }
    let Some(first) = w.first() else { return Ok(()) };
    match first.as_str() {
        // Closing keywords may only take an input redirection (`done < list`).
        "done" | "fi" | "}" => {
            if w.len() == 1 || w[1].starts_with('<') {
                Ok(())
            } else {
                Err(format!("unsupported shell syntax `{}`", shown(w)))
            }
        }
        // `for NAME in WORDS`: the words are data; the body is checked as its
        // own stages.
        "for" => {
            if w.len() >= 2 && is_var_name(&w[1]) && (w.len() == 2 || w[2] == "in") {
                Ok(())
            } else {
                Err(format!("unsupported for-loop `{}`", shown(w)))
            }
        }
        _ => command_verdict(w, depth),
    }
}

/// Variables that may prefix a command: they change formatting, not what runs.
fn safe_env(name: &str, value: &str) -> bool {
    match name {
        "GIT_PAGER" | "PAGER" => matches!(value, "" | "cat" | "less"),
        "LANG" | "LANGUAGE" | "TZ" | "NO_COLOR" | "CLICOLOR" | "CLICOLOR_FORCE" | "TERM"
        | "COLUMNS" | "LINES" | "LESS" | "RUST_BACKTRACE" => true,
        _ => name.starts_with("LC_"),
    }
}

/// `/usr/bin/ls` → `ls`; any other path (`./run.sh`) stays as is and is refused.
fn normalize_exe(exe: &str) -> &str {
    for dir in ["/usr/bin/", "/bin/", "/usr/local/bin/"] {
        if let Some(name) = exe.strip_prefix(dir)
            && !name.contains('/')
        {
            return name;
        }
    }
    exe
}

fn command_verdict(words: &[String], depth: usize) -> Result<(), String> {
    let mut w = words;
    while let Some(first) = w.first()
        && let Some((name, value)) = first.split_once('=')
        && is_var_name(name)
    {
        if !safe_env(name, value) {
            return Err(format!("setting `{name}` can change what runs; drop the assignment"));
        }
        w = &w[1..];
    }
    let Some(exe) = w.first() else { return Ok(()) };
    let exe = normalize_exe(exe);
    let args = &w[1..];
    match exe {
        "xargs" => {
            // `xargs [opts] cmd args`: read-only when `cmd` is.
            const WITH_VALUE: &[&str] = &["-I", "-n", "-L", "-P", "-d", "-E", "-s", "-a"];
            let mut i = 0;
            while i < args.len() && args[i].starts_with('-') {
                i += if WITH_VALUE.contains(&args[i].as_str()) { 2 } else { 1 };
            }
            if i >= args.len() {
                return Err("`xargs` needs an explicit read-only command (e.g. `xargs grep -l foo`)".into());
            }
            command_verdict(&args[i..], depth)
        }
        "time" | "nice" | "timeout" | "command" | "env" | "stdbuf" => wrapper_verdict(exe, args, depth),
        "sh" | "bash" | "zsh" | "dash" => shell_verdict(exe, args, depth),
        "git" => git_verdict(args),
        "find" => find_verdict(args, depth),
        "cargo" => match args.first().map(String::as_str) {
            Some("metadata" | "tree" | "--version" | "-V" | "version" | "locate-project" | "pkgid" | "search" | "--list") => Ok(()),
            _ => Err(format!("`{}` builds or changes files; describe what you would run instead", shown(w))),
        },
        "rustc" | "node" | "npm" | "python" | "python3" | "go" | "deno" | "bun" | "zig" | "java" | "gcc" | "clang" | "make" => {
            if args.len() == 1 && matches!(args[0].as_str(), "--version" | "-V" | "-v" | "version") {
                Ok(())
            } else {
                Err(format!("`{}` runs code; only `{exe} --version` is allowed in read-only mode", shown(w)))
            }
        }
        _ if exe.starts_with('$') => Err(format!("`{exe}` runs a command chosen at run time; name the command explicitly")),
        _ if READ_ONLY_COMMANDS.contains(&exe) => args_verdict(exe, args),
        _ => Err(format!("`{exe}` is not a known read-only command")),
    }
}

fn wrapper_verdict(exe: &str, args: &[String], depth: usize) -> Result<(), String> {
    let mut i = 0;
    match exe {
        "command" if args.first().is_some_and(|a| a == "-v" || a == "-V") => return Ok(()),
        "timeout" => {
            while i < args.len() && args[i].starts_with('-') {
                i += if matches!(args[i].as_str(), "-s" | "-k" | "--signal" | "--kill-after") { 2 } else { 1 };
            }
            i += 1; // the duration
        }
        "env" => {
            while i < args.len() && args[i].starts_with('-') {
                i += if matches!(args[i].as_str(), "-u" | "--unset" | "-C" | "--chdir") { 2 } else { 1 };
            }
        }
        "nice" => {
            while i < args.len() && args[i].starts_with('-') {
                i += if args[i] == "-n" { 2 } else { 1 };
            }
        }
        _ => {
            while i < args.len() && args[i].starts_with('-') {
                i += 1;
            }
        }
    }
    match args.get(i..) {
        Some(rest) if !rest.is_empty() => command_verdict(rest, depth),
        _ => Ok(()),
    }
}

/// `sh -c 'script'` is checked as a script; running a script file is refused.
fn shell_verdict(exe: &str, args: &[String], depth: usize) -> Result<(), String> {
    let mut has_c = false;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "-o" || a == "+o" {
            i += 2;
            continue;
        }
        if a.len() > 1 && a.starts_with('-') && a[1..].chars().all(|c| c.is_ascii_alphabetic()) {
            has_c |= a.contains('c');
            i += 1;
            continue;
        }
        if has_c {
            return verdict_at(a, depth + 1).map_err(|e| format!("inside `{exe} -c`: {e}"));
        }
        break;
    }
    Err(format!("`{exe}` running a script file cannot be checked; run its read-only commands directly"))
}

/// True when an argument is one of `flags` (also as `--flag=value`) or a
/// bundle of short flags (`-dr`) containing one of `short`.
fn has_flag(args: &[String], flags: &[&str], short: &str) -> bool {
    args.iter().any(|a| {
        flags.iter().any(|f| a == f || (f.starts_with("--") && a.starts_with(&format!("{f}="))))
            || (!short.is_empty()
                && a.len() > 2
                && a.starts_with('-')
                && !a.starts_with("--")
                && a[1..].chars().all(|c| c.is_ascii_alphabetic())
                && a[1..].chars().any(|c| short.contains(c)))
    })
}

fn has_positional(args: &[String]) -> bool {
    args.iter().any(|a| !a.starts_with('-'))
}

fn git_verdict(args: &[String]) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--no-pager" | "-P" | "--no-optional-locks" | "--literal-pathspecs" | "--no-replace-objects" | "--bare" => i += 1,
            "-C" => i += 2,
            "-c" | "--config-env" => {
                return Err("`git -c` can make git run other programs; drop the option".into());
            }
            _ if a.starts_with("--git-dir=") || a.starts_with("--work-tree=") || a.starts_with("--namespace=") => i += 1,
            _ if a.starts_with('-') => return Err(format!("unknown git option `{a}`")),
            _ => break,
        }
    }
    let Some(sub) = args.get(i).map(String::as_str) else { return Ok(()) };
    let rest = &args[i + 1..];
    let first = rest.first().map(String::as_str);
    let ok = match sub {
        s if SAFE_GIT.contains(&s) => !has_flag(rest, &["--output", "--ext-diff", "-O", "--open-files-in-pager"], ""),
        "branch" => {
            !has_flag(
                rest,
                &["-d", "-D", "--delete", "-m", "-M", "--move", "-c", "-C", "--copy", "-f", "--force", "-u",
                  "--set-upstream-to", "--unset-upstream", "--edit-description", "-t", "--track", "--no-track"],
                "dDmMcCfut",
            ) && (!has_positional(rest)
                || has_flag(rest, &["--list", "-l", "-a", "--all", "-r", "--remotes", "--contains", "--no-contains",
                                    "--merged", "--no-merged", "--points-at"], ""))
        }
        "tag" => {
            !has_flag(
                rest,
                &["-d", "--delete", "-a", "--annotate", "-s", "--sign", "-u", "--local-user", "-f", "--force",
                  "-m", "--message", "-F", "--file", "-e", "--edit"],
                "dasufmFe",
            ) && (!has_positional(rest)
                || has_flag(rest, &["-l", "--list", "--contains", "--no-contains", "--merged", "--no-merged",
                                    "--points-at", "-n"], ""))
        }
        "stash" => matches!(first, Some("list" | "show")),
        "remote" => matches!(first, None | Some("-v" | "--verbose" | "show" | "get-url")),
        "config" => {
            matches!(first, Some("get" | "list"))
                || (has_flag(rest, &["--get", "--get-all", "--get-regexp", "--list", "-l"], "")
                    && !has_flag(rest, &["--add", "--unset", "--unset-all", "--replace-all", "--rename-section",
                                         "--remove-section", "-e", "--edit"], ""))
        }
        "worktree" => first == Some("list"),
        "notes" => matches!(first, None | Some("list" | "show")),
        "submodule" => matches!(first, None | Some("status" | "summary")),
        "symbolic-ref" => {
            rest.iter().filter(|a| !a.starts_with('-')).count() <= 1 && !has_flag(rest, &["-d", "--delete", "-m"], "")
        }
        "reflog" => !matches!(first, Some("expire" | "delete")),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("`git {sub}` with these arguments can change the repository"))
    }
}

fn find_verdict(args: &[String], depth: usize) -> Result<(), String> {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            a @ ("-delete" | "-fprint" | "-fprint0" | "-fprintf" | "-fls") => {
                return Err(format!("`find {a}` writes or deletes files"));
            }
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let start = i + 1;
                let mut end = start;
                while end < args.len() && args[end] != ";" && args[end] != "+" {
                    end += 1;
                }
                if end == start {
                    return Err("`find -exec` without a command".into());
                }
                command_verdict(&args[start..end], depth).map_err(|e| format!("in `find -exec`: {e}"))?;
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

/// Options that make an otherwise read-only command write or execute.
fn args_verdict(exe: &str, args: &[String]) -> Result<(), String> {
    static AWK_WRITE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\b(?:print|printf)\b[^;}]*(?:>|\|)|\bsystem\s*\(|\bgetline\b|\|&").expect("valid regex")
    });
    let ok = match exe {
        "sed" => !args.iter().any(|a| {
            a.starts_with("-i") || a == "--in-place" || (!a.starts_with('-') && sed_script_writes(a))
        }),
        "awk" => !args.iter().any(|a| AWK_WRITE.is_match(a)),
        "sort" => !has_flag(args, &["--output"], "") && !args.iter().any(|a| a.starts_with("-o")),
        "uniq" => args.iter().filter(|a| !a.starts_with('-')).count() <= 1,
        "tree" => !args.iter().any(|a| a.starts_with("-o")),
        "date" => !has_flag(args, &["-s", "--set"], ""),
        "rg" => !has_flag(args, &["--pre"], ""),
        "fd" => !has_flag(args, &["-x", "-X", "--exec", "--exec-batch"], ""),
        "hostname" => !has_positional(args),
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("`{exe}` with these options writes files or runs commands"))
    }
}

/// A sed script that writes files (`w`, `s///w`) or runs commands (`e`, `s///e`).
fn sed_script_writes(script: &str) -> bool {
    for cmd in script.split(['\n', ';']) {
        let cmd = cmd.trim_start_matches([' ', '{', '}']);
        // Address-less `w file` / `e cmd`, or after a line address like `1,5w`.
        let body = cmd.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ',' | '$' | '!' | ' '));
        if body.starts_with('w') || body.starts_with('W') || body == "e" || body.starts_with("e ") {
            return true;
        }
        if let Some(rest) = body.strip_prefix('s')
            && let Some(delim) = rest.chars().next()
        {
            let parts: Vec<&str> = rest[delim.len_utf8()..].split(delim).collect();
            if parts.len() >= 3 && parts[parts.len() - 1].contains(['w', 'e']) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod read_only_tests {
    use super::{is_read_only_command, read_only_verdict};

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

    #[test]
    fn chained_git_inspection_is_read_only() {
        for cmd in [
            // Blocked in a real session before this classifier was widened.
            "git status --short | head -30 && echo \"═══ BRANCH ═══\" && git branch --show-current && echo \"═══ UPSTREAM ═══\" && git rev-parse --abbrev-ref @{u} 2>/dev/null",
            "git log --oneline -15 && echo \"═══ HEAD ═══\" && git log -1 --stat --format='%H%n%an <%ae>%n%ad%n%n%s%n%n%b'",
            "git -C crates/core log -3", "git --no-pager diff HEAD~1 --stat", "git show HEAD:Cargo.toml | head",
            "git branch -a", "git branch -vv", "git branch --list 'feat/*'", "git tag --list 'v*'", "git tag",
            "git stash list", "git config --get user.name", "git config --list", "git remote -v",
            "git worktree list", "git reflog -10", "git rev-list --count HEAD", "git for-each-ref refs/heads",
        ] {
            assert!(is_read_only_command(cmd), "{cmd}");
        }
        for cmd in [
            "git branch new-feature", "git branch -D x", "git branch -dr origin/x", "git branch -m a b",
            "git tag v1", "git tag -d v1", "git stash", "git stash pop", "git remote add o url",
            "git config user.name x", "git config --unset --get x", "git -c core.pager=x log",
            "git diff --output=x", "git log --ext-diff", "git reflog expire --all", "git push", "git reset --hard",
        ] {
            assert!(!is_read_only_command(cmd), "{cmd}");
        }
    }

    #[test]
    fn loops_conditionals_and_wrappers_are_checked_through() {
        for cmd in [
            "for f in crates/*/Cargo.toml; do echo \"== $f\"; grep -n '^name' \"$f\"; done",
            "for f in a b\ndo\n  wc -l \"$f\"\ndone | sort -n",
            "if [ -f Cargo.toml ]; then cat Cargo.toml; else ls; fi",
            "while read -r f; do wc -l \"$f\"; done < files.txt",
            "find . -name '*.rs' -exec wc -l {} +",
            "find . -name '*.rs' -exec grep -l foo {} \\;",
            "bash -lc 'git log --oneline | head -5'",
            "sh -c \"ls && cat README.md\"",
            "ls\ncat a.txt  # show it",
            "ls # rm -rf x",
            "awk '$3 > 5 {print $1}' f",
            "LC_ALL=C sort f", "GIT_PAGER=cat git log -3", "timeout 5 rg foo", "env", "command -v rg",
            "/usr/bin/ls -la", "cargo metadata --no-deps", "rustc --version", "ls \\\n  -la",
        ] {
            assert!(read_only_verdict(cmd).is_ok(), "{cmd}: {:?}", read_only_verdict(cmd));
        }
        for cmd in [
            "for f in *; do rm \"$f\"; done", "if true; then touch x; fi", "find . -exec rm {} \\;",
            "bash -c 'rm -rf x'", "bash script.sh", "sh -c 'sh -c \"cat > x\"'", "ls\nrm x", "cat <<EOF\nx\nEOF",
            "PATH=/tmp ls", "./run.sh", "$CMD", "xargs -0 rm", "timeout 5 rm x", "env rm x", "uniq a b",
            "sed 's/a/b/e' f", "sed -n '1,5w out' f", "cargo check", "python3 x.py", "(cd x && ls)",
            "fd -e rs -x rm", "rg --pre ./x foo",
        ] {
            assert!(!is_read_only_command(cmd), "{cmd}");
        }
    }

    #[test]
    fn the_verdict_names_what_was_refused() {
        let reason = read_only_verdict("git status && git branch -D old && ls").unwrap_err();
        assert!(reason.contains("git branch"), "{reason}");
        let reason = read_only_verdict("ls && make build").unwrap_err();
        assert!(reason.contains("make"), "{reason}");
        let reason = read_only_verdict("cat a > b").unwrap_err();
        assert!(reason.contains('>'), "{reason}");
    }
}
