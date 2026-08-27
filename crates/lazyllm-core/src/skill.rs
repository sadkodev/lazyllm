use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Metadata parsed from YAML frontmatter of a SKILL.md file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillMetadata {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A discovered skill loaded from a markdown file.
#[derive(Debug, Clone)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    /// The prompt body after stripping frontmatter.
    pub template: String,
    /// Absolute path to the source `SKILL.md` file.
    pub source_path: PathBuf,
}

/// Lightweight skill info for events and TUI display.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone)]
pub struct SkillError(pub String);

impl fmt::Display for SkillError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Skill error: {}", self.0)
    }
}

impl std::error::Error for SkillError {}

impl From<serde_yml::Error> for SkillError {
    fn from(e: serde_yml::Error) -> Self {
        SkillError(format!("YAML parse error: {e}"))
    }
}

impl From<std::io::Error> for SkillError {
    fn from(e: std::io::Error) -> Self {
        SkillError(format!("IO error: {e}"))
    }
}

impl From<serde_json::Error> for SkillError {
    fn from(e: serde_json::Error) -> Self {
        SkillError(format!("JSON parse error: {e}"))
    }
}

// ---------------------------------------------------------------------------
// Lockfile types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
struct SkillsLock {
    version: u32,
    skills: HashMap<String, SkillLockEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct SkillLockEntry {
    source: String,
    #[serde(rename = "sourceType")]
    #[allow(dead_code)]
    source_type: String,
    #[serde(rename = "computedHash")]
    computed_hash: String,
}

// ---------------------------------------------------------------------------
// SkillRegistry
// ---------------------------------------------------------------------------

/// In-memory registry of all discovered skills.
#[derive(Clone)]
pub struct SkillRegistry {
    skills: HashMap<String, Skill>,
}

impl SkillRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self {
            skills: HashMap::new(),
        }
    }

    /// Discover and load all skills from configured sources.
    ///
    /// Search priority (first match wins for a given skill name):
    ///   1. Project `.agents/skills/` — walk up from `project_root`
    ///   2. Global `~/.config/lazyllm/skills/`
    ///
    /// If `skills-lock.json` exists in `project_root`, each skill listed
    /// in the lockfile is hash-verified. Skills that fail verification
    /// are skipped with a `tracing::warn`.
    pub fn load_all(project_root: &Path) -> Result<Self, SkillError> {
        let mut registry = SkillRegistry::new();
        let mut warn_duplicates: Vec<String> = Vec::new();

        let lockfile = load_lockfile(project_root);

        let mut add = |skills: Vec<Skill>, lock: &Option<SkillsLock>| {
            for skill in skills {
                if let Some(lock) = lock
                    && let Some(entry) = lock.skills.get(&skill.name)
                        && !verify_hash(&skill.source_path, &entry.computed_hash) {
                            tracing::warn!(
                                "skill '{}' at {} failed hash verification — skipping",
                                skill.name,
                                skill.source_path.display()
                            );
                            continue;
                        }
                if registry.skills.contains_key(&skill.name) {
                    warn_duplicates.push(format!(
                        "Duplicate skill '{}' found at {} (keeping first)",
                        skill.name,
                        skill.source_path.display()
                    ));
                } else {
                    registry.skills.insert(skill.name.clone(), skill);
                }
            }
        };

        // 1. Project skills: walk up from project_root looking for .agents/skills/
        {
            let mut dir: &Path = project_root;
            loop {
                add(scan_skills_dir(&dir.join(".agents").join("skills")), &lockfile);
                match dir.parent() {
                    Some(parent) if parent != dir => dir = parent,
                    _ => break,
                }
            }
        }

        // 2. Global skills: ~/.config/lazyllm/skills/
        if let Some(home) = dirs::config_dir() {
            add(scan_skills_dir(&home.join("lazyllm").join("skills")), &lockfile);
        }

        for w in &warn_duplicates {
            tracing::warn!("{}", w);
        }

        Ok(registry)
    }

    #[must_use]
    pub fn find(&self, name: &str) -> Option<&Skill> {
        self.skills.get(name)
    }

    #[must_use]
    pub fn list(&self) -> Vec<&Skill> {
        self.skills.values().collect()
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.skills.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }

    /// Render a listing of all skills for system prompt injection.
    #[must_use]
    pub fn render_listing(&self) -> String {
        if self.skills.is_empty() {
            return String::new();
        }
        let mut lines = vec!["## AVAILABLE SKILLS".to_string()];
        let mut skills: Vec<&Skill> = self.skills.values().collect();
        skills.sort_by(|a, b| a.name.cmp(&b.name));
        for skill in skills {
            let tags = if skill.tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", skill.tags.join(", "))
            };
            lines.push(format!(
                "- {} — {}{}",
                skill.name, skill.description, tags
            ));
        }
        lines.join("\n")
    }

    /// Get lightweight `SkillInfo` for all skills (for events/TUI).
    #[must_use]
    pub fn skill_infos(&self) -> Vec<SkillInfo> {
        self.skills
            .values()
            .map(|s| SkillInfo {
                name: s.name.clone(),
                description: s.description.clone(),
            })
            .collect()
    }
}

impl Default for SkillRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Frontmatter parsing
// ---------------------------------------------------------------------------

/// Parse a skill markdown file.
///
/// Expects optional YAML frontmatter delimited by `---`.
/// Returns `None` when the file is empty after trimming.
#[must_use]
pub fn parse_skill_file(content: &str, path: &Path) -> Option<Skill> {
    let content = content.trim();
    if content.is_empty() {
        return None;
    }

    let (name, description, tags, template) = if let Some(after_open) = content.strip_prefix("---") {
        if let Some(close_pos) = after_open.find("\n---") {
            let frontmatter = &after_open[..close_pos];
            let rest = after_open[close_pos + 4..].trim_start_matches(['\r', '\n']);

            let meta: SkillMetadata = serde_yml::from_str(frontmatter).unwrap_or(SkillMetadata {
                name: String::new(),
                description: String::new(),
                tags: Vec::new(),
            });

            let name = if meta.name.is_empty() {
                path.parent()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                    .unwrap_or("unnamed")
                    .to_string()
            } else {
                meta.name
            };

            (name, meta.description, meta.tags, rest.to_string())
        } else {
            // Malformed frontmatter — treat entire content as template.
            let fallback_name = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str())
                .unwrap_or("unnamed")
                .to_string();
            (fallback_name, String::new(), Vec::new(), content.to_string())
        }
    } else {
        // No frontmatter — use parent dir name as skill name.
        let fallback_name = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("unnamed")
            .to_string();
        (fallback_name, String::new(), Vec::new(), content.to_string())
    };

    if template.is_empty() && name.is_empty() {
        return None;
    }

    Some(Skill {
        name,
        description,
        tags,
        template,
        source_path: path.to_path_buf(),
    })
}

// ---------------------------------------------------------------------------
// Directory scanning
// ---------------------------------------------------------------------------

/// Scan a skills directory for `<name>/SKILL.md` files.
///
/// Skills on disk use a subdirectory layout:
///   .agents/skills/bash-defensive-patterns/SKILL.md
///   .agents/skills/rust-best-practices/SKILL.md
///
/// This walks one level deep: for each subdirectory, look for `SKILL.md`.
fn scan_skills_dir(dir: &Path) -> Vec<Skill> {
    let mut skills = Vec::new();
    if !dir.is_dir() {
        return skills;
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(err) => {
            tracing::debug!(dir = %dir.display(), error = %err, "skill: read_dir failed");
            return skills;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            let skill_md = path.join("SKILL.md");
            if skill_md.is_file() {
                match std::fs::read_to_string(&skill_md) {
                    Ok(content) => {
                        if let Some(skill) = parse_skill_file(&content, &skill_md) {
                            skills.push(skill);
                        }
                    }
                    Err(err) => {
                        tracing::debug!(
                            path = %skill_md.display(),
                            error = %err,
                            "skill: read failed"
                        );
                    }
                }
            }
        }
    }

    skills
}

// ---------------------------------------------------------------------------
// Lockfile
// ---------------------------------------------------------------------------

/// Load and parse `skills-lock.json` from the project root.
fn load_lockfile(project_root: &Path) -> Option<SkillsLock> {
    let lock_path = project_root.join("skills-lock.json");
    match std::fs::read_to_string(&lock_path) {
        Ok(content) => match serde_json::from_str::<SkillsLock>(&content) {
            Ok(lock) => {
                tracing::info!(
                    "skill: loaded lockfile with {} entries from {}",
                    lock.skills.len(),
                    lock_path.display()
                );
                Some(lock)
            }
            Err(e) => {
                tracing::warn!("skill: failed to parse lockfile: {}", e);
                None
            }
        },
        Err(_) => None,
    }
}

/// Verify that the SHA-256 hash of a file matches the expected hash.
fn verify_hash(path: &Path, expected: &str) -> bool {
    match std::fs::read(path) {
        Ok(bytes) => {
            let actual = Sha256::digest(&bytes);
            let actual_hex = format!("{actual:x}");
            actual_hex == expected
        }
        Err(err) => {
            tracing::debug!(path = %path.display(), error = %err, "skill: cannot read for hash");
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as IoWrite;

    fn make_temp_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write_file(dir: &Path, name: &str, content: &str) {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(content.as_bytes()).unwrap();
    }

    // ---- parse_skill_file ---------------------------------------------------

    #[test]
    fn test_parse_with_frontmatter() {
        let content = "---\nname: review\ndescription: Review code changes\ntags: [code, review]\n---\n\nPlease review $ARGUMENTS";
        let path = PathBuf::from("review/SKILL.md");
        let skill = parse_skill_file(content, &path).unwrap();
        assert_eq!(skill.name, "review");
        assert_eq!(skill.description, "Review code changes");
        assert_eq!(skill.tags, vec!["code", "review"]);
        assert!(skill.template.contains("$ARGUMENTS"));
    }

    #[test]
    fn test_parse_no_frontmatter_uses_dir_name() {
        let content = "Do something useful.";
        let path = PathBuf::from("my-skill/SKILL.md");
        let skill = parse_skill_file(content, &path).unwrap();
        assert_eq!(skill.name, "my-skill");
        assert_eq!(skill.description, "");
        assert_eq!(skill.template, "Do something useful.");
    }

    #[test]
    fn test_parse_missing_name_uses_dir_name() {
        let content = "---\ndescription: No name field\n---\n\nBody text.";
        let path = PathBuf::from("fallback/SKILL.md");
        let skill = parse_skill_file(content, &path).unwrap();
        assert_eq!(skill.name, "fallback");
        assert_eq!(skill.description, "No name field");
    }

    #[test]
    fn test_parse_empty_returns_none() {
        let skill = parse_skill_file("   ", &PathBuf::from("empty/SKILL.md"));
        assert!(skill.is_none());
    }

    #[test]
    fn test_parse_quoted_frontmatter_values() {
        let content = "---\nname: \"quoted name\"\ndescription: 'single quoted'\n---\nBody.";
        let path = PathBuf::from("x/SKILL.md");
        let skill = parse_skill_file(content, &path).unwrap();
        assert_eq!(skill.name, "quoted name");
        assert_eq!(skill.description, "single quoted");
    }

    // ---- scan_skills_dir ----------------------------------------------------

    #[test]
    fn test_scan_dir_finds_skills() {
        let tmp = make_temp_dir();
        let skills_dir = tmp.path().join(".agents").join("skills");
        write_file(&skills_dir, "review/SKILL.md", "---\nname: review\ndescription: Test\n---\nDo it.");
        write_file(&skills_dir, "debug/SKILL.md", "Debug help.");
        write_file(&skills_dir, "not-md/SKILL.txt", "ignored");

        let skills = scan_skills_dir(&skills_dir);
        assert_eq!(skills.len(), 2);
        let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"review"));
        assert!(names.contains(&"debug"));
    }

    #[test]
    fn test_scan_dir_nonexistent_returns_empty() {
        let skills = scan_skills_dir(Path::new("/nonexistent/path/xyz"));
        assert!(skills.is_empty());
    }

    // ---- load_all + dedup ----------------------------------------------------

    #[test]
    fn test_load_all_from_project_dir() {
        let tmp = make_temp_dir();
        let skills_dir = tmp.path().join(".agents").join("skills");
        write_file(&skills_dir, "myskill/SKILL.md", "---\nname: myskill\ndescription: Test\n---\nDo it.");

        let registry = SkillRegistry::load_all(tmp.path()).unwrap();
        assert!(registry.find("myskill").is_some());
        assert_eq!(registry.find("myskill").unwrap().description, "Test");
        assert_eq!(registry.count(), 1);
    }

    #[test]
    fn test_load_all_empty_when_no_skills() {
        let tmp = make_temp_dir();
        let registry = SkillRegistry::load_all(tmp.path()).unwrap();
        assert!(registry.is_empty());
    }

    #[test]
    fn test_load_all_deduplicates_first_wins() {
        let tmp = make_temp_dir();
        let proj_skills = tmp.path().join(".agents").join("skills");
        write_file(&proj_skills, "dup/SKILL.md", "---\nname: dup\ndescription: project\n---\nProject.");

        let global_dir = tmp.path().join("global");
        write_file(&global_dir, "dup/SKILL.md", "---\nname: dup\ndescription: global\n---\nGlobal.");

        // Manually test dedup by scanning both dirs
        let mut registry = SkillRegistry::new();
        let mut skills = scan_skills_dir(&proj_skills);
        skills.extend(scan_skills_dir(&global_dir));
        for skill in skills {
            if !registry.skills.contains_key(&skill.name) {
                registry.skills.insert(skill.name.clone(), skill);
            }
        }
        assert_eq!(registry.find("dup").unwrap().description, "project");
    }

    // ---- lockfile + hash verification ---------------------------------------

    #[test]
    fn test_verify_hash_correct() {
        let tmp = make_temp_dir();
        let file_path = tmp.path().join("test.txt");
        std::fs::write(&file_path, "hello world").unwrap();
        let bytes = std::fs::read(&file_path).unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        assert!(verify_hash(&file_path, &hash));
    }

    #[test]
    fn test_verify_hash_incorrect() {
        let tmp = make_temp_dir();
        let file_path = tmp.path().join("test.txt");
        std::fs::write(&file_path, "hello world").unwrap();
        assert!(!verify_hash(&file_path, "deadbeef"));
    }

    #[test]
    fn test_verify_hash_missing_file() {
        assert!(!verify_hash(Path::new("/nonexistent/file"), "anyhash"));
    }

    #[test]
    fn test_load_lockfile_valid() {
        let tmp = make_temp_dir();
        let lock_content = r#"{
            "version": 1,
            "skills": {
                "test-skill": {
                    "source": "some/repo",
                    "sourceType": "registry",
                    "computedHash": "abc123"
                }
            }
        }"#;
        write_file(tmp.path(), "skills-lock.json", lock_content);
        let lock = load_lockfile(tmp.path());
        assert!(lock.is_some());
        assert_eq!(lock.unwrap().skills.len(), 1);
    }

    #[test]
    fn test_load_lockfile_missing() {
        let tmp = make_temp_dir();
        assert!(load_lockfile(tmp.path()).is_none());
    }

    #[test]
    fn test_load_lockfile_malformed() {
        let tmp = make_temp_dir();
        write_file(tmp.path(), "skills-lock.json", "{ not valid json }");
        assert!(load_lockfile(tmp.path()).is_none());
    }

    // ---- render_listing -----------------------------------------------------

    #[test]
    fn test_render_listing_empty() {
        let registry = SkillRegistry::new();
        assert_eq!(registry.render_listing(), "");
    }

    #[test]
    fn test_render_listing_with_skills() {
        let mut registry = SkillRegistry::new();
        registry.skills.insert(
            "rust-best-practices".to_string(),
            Skill {
                name: "rust-best-practices".to_string(),
                description: "Guide for Rust".to_string(),
                tags: vec!["rust".to_string()],
                template: "Body".to_string(),
                source_path: PathBuf::from("test"),
            },
        );
        let listing = registry.render_listing();
        assert!(listing.contains("## AVAILABLE SKILLS"));
        assert!(listing.contains("rust-best-practices — Guide for Rust [rust]"));
    }

    // ---- skill_infos ---------------------------------------------------------

    #[test]
    fn test_skill_infos() {
        let mut registry = SkillRegistry::new();
        registry.skills.insert(
            "test".to_string(),
            Skill {
                name: "test".to_string(),
                description: "Test skill".to_string(),
                tags: Vec::new(),
                template: "body".to_string(),
                source_path: PathBuf::from("test"),
            },
        );
        let infos = registry.skill_infos();
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].name, "test");
        assert_eq!(infos[0].description, "Test skill");
    }
}
