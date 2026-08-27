use std::fmt;

const WHITESPACE: &[u8] = b" \t\r\n";

#[derive(Debug, Clone, PartialEq)]
pub enum LexError {
    EmbeddedNul,
    InvalidUtf8,
    MalformedEscape,
    UnbalancedQuote,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LexError::EmbeddedNul => write!(f, "embedded nul byte"),
            LexError::InvalidUtf8 => write!(f, "invalid utf-8"),
            LexError::MalformedEscape => write!(f, "malformed trailing escape"),
            LexError::UnbalancedQuote => write!(f, "unbalanced quote"),
        }
    }
}

impl std::error::Error for LexError {}

#[derive(Debug, Clone)]
pub struct PipeSegment {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct ArgvToken {
    pub raw: String,
    pub value: String,
    pub start: usize,
    pub end: usize,
    pub quoted: bool,
}

#[derive(Debug, Clone)]
pub struct Argv {
    pub tokens: Vec<ArgvToken>,
}

impl Argv {
    #[must_use]
    pub fn empty() -> Self { Self { tokens: Vec::new() } }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RedirectionKind {
    ReadPath,
    WritePath,
    ReadWritePath,
    Unsupported,
}

struct ShellScan {
    in_single: bool,
    in_double: bool,
    escaped: bool,
}

impl ShellScan {
    fn new() -> Self { Self { in_single: false, in_double: false, escaped: false } }

    fn unquoted(&mut self, input: &[u8], index: usize) -> Result<Option<u8>, LexError> {
        let ch = input[index];
        if self.escaped {
            self.escaped = false;
            return Ok(None);
        }
        if ch == b'\\' && !self.in_single {
            if index + 1 >= input.len() { return Err(LexError::MalformedEscape); }
            self.escaped = true;
            return Ok(None);
        }
        if ch == b'\'' && !self.in_double {
            self.in_single = !self.in_single;
            return Ok(None);
        }
        if ch == b'"' && !self.in_single {
            self.in_double = !self.in_double;
            return Ok(None);
        }
        if self.in_single || self.in_double { return Ok(None); }
        Ok(Some(ch))
    }

    fn finish(&self) -> Result<(), LexError> {
        if self.escaped { return Err(LexError::MalformedEscape); }
        if self.in_single || self.in_double { return Err(LexError::UnbalancedQuote); }
        Ok(())
    }
}

pub fn check_input(input: &str) -> Result<(), LexError> {
    if input.bytes().any(|b| b == 0) { return Err(LexError::EmbeddedNul); }
    Ok(())
}

fn is_whitespace(ch: u8) -> bool {
    WHITESPACE.contains(&ch)
}

fn trim_segment(command: &[u8], raw_start: usize, raw_end: usize) -> PipeSegment {
    let mut start = raw_start;
    let mut end = raw_end;
    while start < end && is_whitespace(command[start]) { start += 1; }
    while end > start && is_whitespace(command[end - 1]) { end -= 1; }
    PipeSegment {
        text: String::from_utf8_lossy(&command[start..end]).to_string(),
        start,
        end,
    }
}

pub fn pipe_segments(command: &str) -> Result<Vec<PipeSegment>, LexError> {
    check_input(command)?;
    let bytes = command.as_bytes();
    let mut segments = Vec::new();
    let mut scan = ShellScan::new();
    let mut segment_start = 0usize;

    let mut i = 0usize;
    while i < bytes.len() {
        let pos = i;
        let ch = scan.unquoted(bytes, i)?.unwrap_or_continue();
        i += 1;
        let ch = match ch { Some(c) => c, None => continue };

        if ch == b'|' {
            if pos > 0 && bytes[pos - 1] == b'>' { continue; }
            if i < bytes.len() && bytes[i] == b'|' {
                i += 1;
                continue;
            }
            segments.push(trim_segment(bytes, segment_start, pos));
            segment_start = i;
        }
    }
    scan.finish()?;
    segments.push(trim_segment(bytes, segment_start, bytes.len()));
    Ok(segments)
}

trait UnwrapOrContinue { fn unwrap_or_continue(self) -> Option<u8>; }
impl UnwrapOrContinue for Option<u8> {
    fn unwrap_or_continue(self) -> Option<u8> { self }
}

#[must_use]
pub fn unsafe_compound_indicator(command: &str) -> bool {
    if check_input(command).is_err() { return true; }
    let bytes = command.as_bytes();
    let mut scan = ShellScan::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = match scan.unquoted(bytes, i) {
            Ok(c) => c,
            Err(_) => return true,
        };
        i += 1;
        let ch = match ch { Some(c) => c, None => continue };

        if ch == b'$' && i < bytes.len() && bytes[i] == b'(' { return true; }
        if ch == b'`' { return true; }
        if ch == b'(' || ch == b')' || ch == b'{' || ch == b'}' { return true; }
        if ch == b';' || ch == b'\n' { return true; }
        if ch == b'&' {
            if i < bytes.len() && bytes[i] == b'>' { continue; }
            if i >= 2 && bytes[i - 2] == b'>' { continue; }
            return true;
        }
        if ch == b'|' && i < bytes.len() && bytes[i] == b'|' { return true; }
    }
    scan.finish().is_err()
}

#[must_use]
pub fn has_shell_metachar(value: &str) -> bool {
    for ch in value.bytes() {
        match ch {
            b';' | b'&' | b'|' | b'(' | b')' | b'{' | b'}' | b'<' | b'>' | b'$' | b'`' | b'\'' | b'"' => return true,
            _ => {}
        }
    }
    false
}

fn redirection_operator_len(input: &[u8], start: usize) -> Option<usize> {
    let ch = input[start];
    if ch == b'&' && start + 1 < input.len() && input[start + 1] == b'>' {
        if start + 2 < input.len() && input[start + 2] == b'>' { return Some(3); }
        return Some(2);
    }
    if ch == b'<' {
        if start + 2 < input.len() && input[start + 1] == b'<' && input[start + 2] == b'<' { return Some(3); }
        if start + 1 < input.len() && (input[start + 1] == b'<' || input[start + 1] == b'&' || input[start + 1] == b'>') { return Some(2); }
        return Some(1);
    }
    if ch == b'>' {
        if start + 1 < input.len() && (input[start + 1] == b'>' || input[start + 1] == b'|' || input[start + 1] == b'&') { return Some(2); }
        return Some(1);
    }
    None
}

#[must_use]
pub fn redirection_kind(value: &str) -> Option<RedirectionKind> {
    match value {
        "<" => Some(RedirectionKind::ReadPath),
        "<>" => Some(RedirectionKind::ReadWritePath),
        "<<" | "<<<" | "<&" => Some(RedirectionKind::Unsupported),
        ">" | ">>" | ">|" | "&>" | "&>>" | ">&" => Some(RedirectionKind::WritePath),
        _ => None,
    }
}

fn control_operator_len(input: &[u8], start: usize) -> Option<usize> {
    match input[start] {
        b';' | b'(' | b')' | b'{' | b'}' => Some(1),
        b'|' => if start + 1 < input.len() && input[start + 1] == b'|' { Some(2) } else { Some(1) },
        b'&' => if start + 1 < input.len() && input[start + 1] == b'&' { Some(2) } else { Some(1) },
        _ => None,
    }
}

fn finish_token(
    tokens: &mut Vec<ArgvToken>,
    value: &mut String,
    command: &[u8],
    start: usize,
    end: usize,
    quoted: bool,
) {
    let owned = std::mem::take(value);
    tokens.push(ArgvToken {
        raw: String::from_utf8_lossy(&command[start..end]).to_string(),
        value: owned,
        start,
        end,
        quoted,
    });
}

fn append_operator_token(
    tokens: &mut Vec<ArgvToken>,
    command: &[u8],
    start: usize,
    end: usize,
) {
    tokens.push(ArgvToken {
        raw: String::from_utf8_lossy(&command[start..end]).to_string(),
        value: String::from_utf8_lossy(&command[start..end]).to_string(),
        start,
        end,
        quoted: false,
    });
}

pub fn tokenize_argv(command: &str) -> Result<Argv, LexError> {
    check_input(command)?;
    let bytes = command.as_bytes();
    let mut tokens = Vec::new();
    let mut value = String::new();
    let mut token_start = 0usize;
    let mut token_active = false;
    let mut token_quoted = false;
    let mut in_single = false;
    let mut in_double = false;

    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i];

        if !in_single && !in_double {
            if is_whitespace(ch) {
                if token_active { finish_token(&mut tokens, &mut value, bytes, token_start, i, token_quoted); }
                token_active = false;
                token_quoted = false;
                i += 1;
                continue;
            }
            if let Some(op_len) = redirection_operator_len(bytes, i) {
                if token_active { finish_token(&mut tokens, &mut value, bytes, token_start, i, token_quoted); }
                append_operator_token(&mut tokens, bytes, i, i + op_len);
                token_active = false;
                token_quoted = false;
                i += op_len;
                continue;
            }
            if let Some(op_len) = control_operator_len(bytes, i) {
                if token_active { finish_token(&mut tokens, &mut value, bytes, token_start, i, token_quoted); }
                append_operator_token(&mut tokens, bytes, i, i + op_len);
                token_active = false;
                token_quoted = false;
                i += op_len;
                continue;
            }
        }

        if !token_active {
            token_start = i;
            token_active = true;
        }

        if ch == b'\'' && !in_double {
            in_single = !in_single;
            token_quoted = true;
            i += 1;
            continue;
        }
        if ch == b'"' && !in_single {
            in_double = !in_double;
            token_quoted = true;
            i += 1;
            continue;
        }
        if ch == b'\\' && !in_single {
            if i + 1 >= bytes.len() { return Err(LexError::MalformedEscape); }
            value.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }

        value.push(ch as char);
        i += 1;
    }

    if in_single || in_double { return Err(LexError::UnbalancedQuote); }
    if token_active { finish_token(&mut tokens, &mut value, bytes, token_start, bytes.len(), token_quoted); }
    Ok(Argv { tokens })
}

#[must_use]
pub fn is_safe_env_assignment(token: &str) -> bool {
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

fn is_signed_integer(value: &str) -> bool {
    if value.is_empty() { return false; }
    let start = usize::from(value.starts_with('+') || value.starts_with('-'));
    if start >= value.len() { return false; }
    value[start..].chars().all(|c| c.is_ascii_digit())
}

fn is_duration(value: &str) -> bool {
    if value.is_empty() { return false; }
    let bytes = value.as_bytes();
    let mut saw_digit = false;
    let mut saw_dot = false;
    for (i, &ch) in bytes.iter().enumerate() {
        if ch.is_ascii_digit() { saw_digit = true; continue; }
        if ch == b'.' && !saw_dot && i + 1 < bytes.len() { saw_dot = true; continue; }
        if i + 1 == bytes.len() && matches!(ch, b's' | b'm' | b'h' | b'd') { return saw_digit; }
        return false;
    }
    saw_digit
}

fn is_signal(value: &str) -> bool {
    !value.is_empty() && value.chars().all(char::is_alphanumeric)
}

#[must_use]
pub fn wrapper_strip_argv(argv: &[ArgvToken]) -> Option<&[ArgvToken]> {
    let mut rest = argv;
    loop {
        if rest.is_empty() { return Some(rest); }
        if is_safe_env_assignment(&rest[0].value) {
            rest = &rest[1..];
            continue;
        }
        let command = &rest[0].value;
        if command == "env" {
            rest = strip_env(rest)?;
            continue;
        }
        if command == "nice" {
            rest = strip_nice(rest)?;
            continue;
        }
        if command == "stdbuf" {
            rest = strip_stdbuf(rest)?;
            continue;
        }
        if command == "unbuffer" || command == "nohup" {
            if rest.len() < 2 { return None; }
            rest = &rest[1..];
            continue;
        }
        if command == "time" {
            rest = strip_time(rest)?;
            continue;
        }
        if command == "timeout" {
            rest = strip_timeout(rest)?;
            continue;
        }
        return Some(rest);
    }
}

fn strip_env(argv: &[ArgvToken]) -> Option<&[ArgvToken]> {
    let mut index = 1;
    let mut saw_assignment = false;
    while index < argv.len() && is_safe_env_assignment(&argv[index].value) {
        saw_assignment = true;
        index += 1;
    }
    if !saw_assignment || index >= argv.len() { return None; }
    Some(&argv[index..])
}

fn strip_nice(argv: &[ArgvToken]) -> Option<&[ArgvToken]> {
    let mut index = 1;
    if index < argv.len() {
        let arg = &argv[index].value;
        if arg == "-n" || arg == "--adjustment" {
            if index + 1 >= argv.len() || !is_signed_integer(&argv[index + 1].value) { return None; }
            index += 2;
        } else if arg.starts_with("--adjustment=") {
            if !is_signed_integer(&arg["--adjustment=".len()..]) { return None; }
            index += 1;
        } else if arg.len() > 1 && arg.starts_with('-') && is_signed_integer(&arg[1..]) {
            index += 1;
        }
    }
    if index >= argv.len() { return None; }
    Some(&argv[index..])
}

fn strip_stdbuf(argv: &[ArgvToken]) -> Option<&[ArgvToken]> {
    let mut index = 1;
    let mut saw_option = false;
    while index < argv.len() {
        let arg = &argv[index].value;
        if !arg.starts_with('-') { break; }
        saw_option = true;
        if arg == "-i" || arg == "-o" || arg == "-e" || arg == "--input" || arg == "--output" || arg == "--error" {
            if index + 1 >= argv.len() || has_shell_metachar(&argv[index + 1].raw) { return None; }
            index += 2;
            continue;
        }
        if arg.starts_with("-i") || arg.starts_with("-o") || arg.starts_with("-e") ||
           arg.starts_with("--input=") || arg.starts_with("--output=") || arg.starts_with("--error=") {
            if has_shell_metachar(&argv[index].raw) { return None; }
            index += 1;
            continue;
        }
        return None;
    }
    if !saw_option || index >= argv.len() { return None; }
    Some(&argv[index..])
}

fn strip_time(argv: &[ArgvToken]) -> Option<&[ArgvToken]> {
    let mut index = 1;
    while index < argv.len() && argv[index].value == "-p" { index += 1; }
    if index >= argv.len() { return None; }
    Some(&argv[index..])
}

fn strip_timeout(argv: &[ArgvToken]) -> Option<&[ArgvToken]> {
    let mut index = 1;
    while index < argv.len() {
        let arg = &argv[index].value;
        if !arg.starts_with('-') || arg == "-" { break; }
        if arg == "--foreground" || arg == "--preserve-status" || arg == "--verbose" || arg == "-v" {
            index += 1;
            continue;
        }
        if arg == "-k" || arg == "--kill-after" {
            if index + 1 >= argv.len() || !is_duration(&argv[index + 1].value) || has_shell_metachar(&argv[index + 1].raw) { return None; }
            index += 2;
            continue;
        }
        if arg == "-s" || arg == "--signal" {
            if index + 1 >= argv.len() || !is_signal(&argv[index + 1].value) || has_shell_metachar(&argv[index + 1].raw) { return None; }
            index += 2;
            continue;
        }
        if arg.starts_with("--kill-after=") {
            if !is_duration(&arg["--kill-after=".len()..]) || has_shell_metachar(&argv[index].raw) { return None; }
            index += 1;
            continue;
        }
        if arg.starts_with("--signal=") {
            if !is_signal(&arg["--signal=".len()..]) || has_shell_metachar(&argv[index].raw) { return None; }
            index += 1;
            continue;
        }
        return None;
    }
    if index >= argv.len() || !is_duration(&argv[index].value) || has_shell_metachar(&argv[index].raw) { return None; }
    index += 1;
    if index >= argv.len() { return None; }
    Some(&argv[index..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pipe_segments_unquoted() {
        let segs = pipe_segments("printf a | grep a | wc -l").unwrap();
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].text, "printf a");
        assert_eq!(segs[1].text, "grep a");
        assert_eq!(segs[2].text, "wc -l");
    }

    #[test]
    fn test_pipe_segments_quoted() {
        let segs = pipe_segments("printf 'a|b' | grep \"c|d\"").unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "printf 'a|b'");
        assert_eq!(segs[1].text, "grep \"c|d\"");
    }

    #[test]
    fn test_pipe_segments_escaped() {
        let segs = pipe_segments("printf a\\|b | cat").unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "printf a\\|b");
    }

    #[test]
    fn test_pipe_segments_logical_or() {
        let segs = pipe_segments("grep x file || true").unwrap();
        assert_eq!(segs.len(), 1);
    }

    #[test]
    fn test_pipe_segments_redirect_pipe() {
        let segs = pipe_segments("printf x >| out | cat").unwrap();
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "printf x >| out");
    }

    #[test]
    fn test_pipe_segments_unbalanced() {
        assert_eq!(pipe_segments("printf 'x | cat").unwrap_err(), LexError::UnbalancedQuote);
    }

    #[test]
    fn test_tokenize_argv_quoted() {
        let argv = tokenize_argv("grep 'hello world' \"file name.txt\"").unwrap();
        assert_eq!(argv.tokens.len(), 3);
        assert_eq!(argv.tokens[1].value, "hello world");
        assert_eq!(argv.tokens[2].value, "file name.txt");
        assert!(argv.tokens[1].quoted);
    }

    #[test]
    fn test_tokenize_argv_offsets() {
        let argv = tokenize_argv("  cat 'a b'").unwrap();
        assert_eq!(argv.tokens[0].start, 2);
        assert_eq!(argv.tokens[0].end, 5);
        assert_eq!(argv.tokens[1].raw, "'a b'");
    }

    #[test]
    fn test_tokenize_argv_escaped_space() {
        let argv = tokenize_argv("cat file\\ name.txt").unwrap();
        assert_eq!(argv.tokens.len(), 2);
        assert_eq!(argv.tokens[1].value, "file name.txt");
    }

    #[test]
    fn test_tokenize_argv_redirections() {
        let argv = tokenize_argv("printf ok>out.txt &>> log.txt >&err.txt < in.txt").unwrap();
        assert_eq!(argv.tokens[2].value, ">");
        assert_eq!(argv.tokens[4].value, "&>>");
        assert_eq!(argv.tokens[6].value, ">&");
    }

    #[test]
    fn test_redirection_kind() {
        assert_eq!(redirection_kind("<"), Some(RedirectionKind::ReadPath));
        assert_eq!(redirection_kind(">"), Some(RedirectionKind::WritePath));
        assert_eq!(redirection_kind(">>"), Some(RedirectionKind::WritePath));
        assert_eq!(redirection_kind("<<"), Some(RedirectionKind::Unsupported));
        assert_eq!(redirection_kind("|"), None);
    }

    #[test]
    fn test_unsafe_compound_subshell() {
        assert!(unsafe_compound_indicator("echo $(pwd)"));
        assert!(unsafe_compound_indicator("(cd src; make)"));
        assert!(unsafe_compound_indicator("{ echo hi; }"));
        assert!(!unsafe_compound_indicator("grep '(' file"));
    }

    #[test]
    fn test_unsafe_compound_logical() {
        assert!(unsafe_compound_indicator("cd src && touch x"));
        assert!(unsafe_compound_indicator("grep x file || true"));
        assert!(unsafe_compound_indicator("sleep 1 &"));
        assert!(!unsafe_compound_indicator("printf a | grep a"));
    }

    #[test]
    fn test_unsafe_compound_escaped() {
        assert!(!unsafe_compound_indicator("printf \\& \\| \\;"));
    }

    #[test]
    fn test_wrapper_strip() {
        let argv = tokenize_argv("env NODE_ENV=prod nice -n 5 timeout --foreground 10s grep x file").unwrap();
        let stripped = wrapper_strip_argv(&argv.tokens).unwrap();
        assert_eq!(stripped[0].value, "grep");
        assert_eq!(stripped[2].value, "file");
    }

    #[test]
    fn test_wrapper_strip_decline() {
        let argv = tokenize_argv("env -i grep x").unwrap();
        assert!(wrapper_strip_argv(&argv.tokens).is_none());
    }

    #[test]
    fn test_tokenize_empty() {
        let argv = tokenize_argv("   \t ").unwrap();
        assert_eq!(argv.tokens.len(), 0);
    }

    #[test]
    fn test_tokenize_unbalanced() {
        assert_eq!(tokenize_argv("\"unterminated").unwrap_err(), LexError::UnbalancedQuote);
    }

    #[test]
    fn test_has_shell_metachar() {
        assert!(has_shell_metachar("a;b"));
        assert!(has_shell_metachar("a|b"));
        assert!(has_shell_metachar("$HOME"));
        assert!(!has_shell_metachar("plain_text"));
    }
}
