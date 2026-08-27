# Rust QA Improvements Plan

**Status:** ACTIVE — first batch of fixes applied
**Created:** 2026-08-26
**Goal:** Reach "A+" on the Apollo Rust best practices checklist.

## Progress

### Done ✅

- **Workspace lints configured** (conservative: warn) — `Cargo.toml`
  + all 7 crates have `[lints] workspace = true`
- **754 safe auto-fixes applied** — `cargo clippy --fix` reduced
  warnings from 1651 → 897 (−45%)
- **17 tests renamed** to `xxx_should_yyy_when_zzz` convention per
  chapter 5 of the Rust skill

### In progress 🔄

- **897 remaining clippy warnings** — need manual fixes:
  - 121 `missing_docs` — `# Errors` / `# Panics` sections on public fns
  - 172 `cast_possible_truncation` — replace `as usize` with `usize::try_from`
  - 146 `needless_pass_by_value` — change `String` params to `&str`
  - 123 `too_many_lines` — split long functions (>100 lines)
  - 113 `unused` / `dead_code` — remove or `#[expect]` with reason
  - 23 `redundant_clone` — remove `.clone()` where ownership isn't transferred

### Pending ⏸

- **Bump conservative lints to `deny`** — once the 897 warnings are
  down to <50, promote `clippy::all` and `redundant_clone` to `deny`
- **Add `#![deny(missing_docs)]`** to each crate's `lib.rs` — currently
  no crate enforces doc comments on public APIs
- **Purge `lazyllm-core` of TUI/storage deps** — see
  `docs/plans/core-purge.md`
- **CI gate** — add `cargo clippy --workspace --all-targets -- -D warnings`
  to CI so new warnings block merges

## Verification procedure

```bash
# Build + test
cargo build --workspace && cargo test --workspace --lib

# Clippy with workspace lints active
cargo clippy --workspace --all-targets 2>&1 | grep "warning:" | wc -l
# Target: 0

# Pedantic mode (aspirational)
cargo clippy --workspace --all-targets -- -W clippy::pedantic 2>&1 | grep "warning:" | wc -l
# Target: <50
```

## Skill reference

- `.agents/skills/rust-best-practices/references/chapter_02.md` (linting)
- `.agents/skills/rust-best-practices/references/chapter_05.md` (testing)
- `.agents/skills/rust-best-practices/references/chapter_06.md` (dispatch)
- `.agents/skills/rust-best-practices/references/chapter_08.md` (docs)
