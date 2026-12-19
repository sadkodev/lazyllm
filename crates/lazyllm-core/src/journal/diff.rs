//! What one tool call did to one file, as structured hunks.
//!
//! Computed from the file's content before and after the call, so it is
//! exact per call (unlike `git diff`, which mixes every change since the
//! last commit and says nothing outside a repository or for new files).

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use similar::{ChangeTag, TextDiff};

/// Identity of a file's content. Stable across runs (first 8 bytes of
/// SHA-256), used to tell versions apart, not for security.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileVersion(pub u64);

impl FileVersion {
    pub fn of(content: &[u8]) -> Self {
        let digest = Sha256::digest(content);
        let mut first = [0u8; 8];
        first.copy_from_slice(&digest[..8]);
        Self(u64::from_be_bytes(first))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", content = "text", rename_all = "snake_case")]
pub enum DiffLine {
    Context(String),
    Added(String),
    Removed(String),
}

/// One hunk. Line numbers are 1-based, as in unified diffs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    /// Relative to the workspace root when inside it.
    pub path: PathBuf,
    /// `None`: the file did not exist (created).
    pub before: Option<FileVersion>,
    /// `None`: the file no longer exists (deleted).
    pub after: Option<FileVersion>,
    pub added: u32,
    pub removed: u32,
    pub hunks: Vec<Hunk>,
    /// Not text: versions are recorded, hunks are not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// Hunk lines were cut at [`MAX_DIFF_LINES`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// Lines of context around each change.
const CONTEXT: usize = 3;
/// Diff lines kept per change; the counts stay exact.
pub const MAX_DIFF_LINES: usize = 2_000;
/// A pathological diff gives up on minimality after this long.
const DIFF_TIMEOUT: Duration = Duration::from_millis(250);

impl FileChange {
    /// Change between two states of `path` (`None` = absent). Returns
    /// `None` when nothing changed.
    pub fn compute(path: impl Into<PathBuf>, before: Option<&[u8]>, after: Option<&[u8]>) -> Option<Self> {
        let v_before = before.map(FileVersion::of);
        let v_after = after.map(FileVersion::of);
        if v_before == v_after {
            return None;
        }
        let mut change = Self {
            path: path.into(),
            before: v_before,
            after: v_after,
            added: 0,
            removed: 0,
            hunks: Vec::new(),
            binary: false,
            truncated: false,
        };
        let (Ok(old), Ok(new)) = (
            std::str::from_utf8(before.unwrap_or_default()),
            std::str::from_utf8(after.unwrap_or_default()),
        ) else {
            change.binary = true;
            return Some(change);
        };

        let diff = TextDiff::configure().timeout(DIFF_TIMEOUT).diff_lines(old, new);
        let mut kept = 0usize;
        for group in diff.grouped_ops(CONTEXT) {
            let (Some(first), Some(last)) = (group.first(), group.last()) else { continue };
            let old_range = first.old_range().start..last.old_range().end;
            let new_range = first.new_range().start..last.new_range().end;
            let mut lines = Vec::new();
            for op in &group {
                for c in diff.iter_changes(op) {
                    let text = c.value().trim_end_matches(['\n', '\r']).to_string();
                    let line = match c.tag() {
                        ChangeTag::Equal => DiffLine::Context(text),
                        ChangeTag::Insert => {
                            change.added += 1;
                            DiffLine::Added(text)
                        }
                        ChangeTag::Delete => {
                            change.removed += 1;
                            DiffLine::Removed(text)
                        }
                    };
                    if kept < MAX_DIFF_LINES {
                        lines.push(line);
                        kept += 1;
                    } else {
                        change.truncated = true;
                    }
                }
            }
            if !lines.is_empty() {
                change.hunks.push(Hunk {
                    old_start: line_no(old_range.start, old_range.len()),
                    old_len: count(old_range.len()),
                    new_start: line_no(new_range.start, new_range.len()),
                    new_len: count(new_range.len()),
                    lines,
                });
            }
        }
        Some(change)
    }

    pub fn is_created(&self) -> bool {
        self.before.is_none()
    }

    pub fn is_deleted(&self) -> bool {
        self.after.is_none()
    }

    /// The change as unified-diff text (what `git diff` would print).
    pub fn unified(&self) -> String {
        let name = self.path.display();
        let old = if self.is_created() { "/dev/null".to_string() } else { format!("a/{name}") };
        let new = if self.is_deleted() { "/dev/null".to_string() } else { format!("b/{name}") };
        let mut out = format!("--- {old}\n+++ {new}\n");
        if self.binary {
            out.push_str("Binary files differ\n");
            return out;
        }
        for h in &self.hunks {
            let _ = writeln!(out, "@@ -{},{} +{},{} @@", h.old_start, h.old_len, h.new_start, h.new_len);
            for line in &h.lines {
                let (mark, text) = match line {
                    DiffLine::Context(t) => (' ', t),
                    DiffLine::Added(t) => ('+', t),
                    DiffLine::Removed(t) => ('-', t),
                };
                out.push(mark);
                out.push_str(text);
                out.push('\n');
            }
        }
        if self.truncated {
            out.push_str("… diff truncated\n");
        }
        out
    }
}

/// Unified-diff start line: 1-based, or 0 for an empty range at the top.
fn line_no(start: usize, len: usize) -> u32 {
    if len == 0 { count(start) } else { count(start + 1) }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_content_is_no_change() {
        assert!(FileChange::compute("a.txt", Some(b"x\n"), Some(b"x\n")).is_none());
        assert!(FileChange::compute("a.txt", None, None).is_none());
    }

    #[test]
    fn edit_produces_exact_hunks() {
        let before = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let after = "a\nb\nc\nD\ne\nf\ng\nh\n";
        let c = FileChange::compute("x.txt", Some(before.as_bytes()), Some(after.as_bytes())).unwrap();
        assert_eq!((c.added, c.removed), (1, 1));
        assert_eq!(c.hunks.len(), 1);
        let h = &c.hunks[0];
        assert_eq!((h.old_start, h.old_len, h.new_start, h.new_len), (1, 7, 1, 7));
        assert!(h.lines.contains(&DiffLine::Removed("d".into())));
        assert!(h.lines.contains(&DiffLine::Added("D".into())));
        let text = c.unified();
        assert!(text.starts_with("--- a/x.txt\n+++ b/x.txt\n@@ -1,7 +1,7 @@\n"), "{text}");
        assert!(text.contains("\n-d\n+D\n"));
    }

    #[test]
    fn created_and_deleted_files() {
        let c = FileChange::compute("new.py", None, Some(b"print(1)\nprint(2)\n")).unwrap();
        assert!(c.is_created());
        assert_eq!(c.added, 2);
        assert!(c.unified().starts_with("--- /dev/null\n+++ b/new.py\n@@ -0,0 +1,2 @@\n"));

        let d = FileChange::compute("old.py", Some(b"x\n"), None).unwrap();
        assert!(d.is_deleted());
        assert_eq!(d.removed, 1);
    }

    #[test]
    fn binary_content_keeps_versions_only() {
        let c = FileChange::compute("img.png", Some(&[0xff, 0x00, 0xfe]), Some(&[0xff, 0x01])).unwrap();
        assert!(c.binary && c.hunks.is_empty());
        assert_ne!(c.before, c.after);
    }

    #[test]
    fn huge_changes_are_cut_but_counted() {
        let after: String = (0..5_000).fold(String::new(), |mut s, i| {
            let _ = writeln!(s, "line {i}");
            s
        });
        let c = FileChange::compute("big.txt", None, Some(after.as_bytes())).unwrap();
        assert_eq!(c.added, 5_000);
        assert!(c.truncated);
        let kept: usize = c.hunks.iter().map(|h| h.lines.len()).sum();
        assert_eq!(kept, MAX_DIFF_LINES);
    }

    #[test]
    fn versions_are_stable() {
        assert_eq!(FileVersion::of(b"hello"), FileVersion::of(b"hello"));
        assert_ne!(FileVersion::of(b"hello"), FileVersion::of(b"hello!"));
        // Fixed value: persisted journals must keep matching.
        assert_eq!(FileVersion::of(b"hello").0, 0x2cf2_4dba_5fb0_a30e);
    }
}
