use lazyllm_core::security::RiskLevel;

pub struct Guardian;

impl Guardian {
    /// Classifies a shell command by risk level.
    #[must_use]
    pub fn classify_command(command: &str) -> RiskLevel {
        let cmd = command.trim().to_lowercase();

        // --- Critical Risk: Forbidden patterns ---
        if Self::is_fork_bomb(&cmd) {
            return RiskLevel::Critical;
        }

        if cmd.contains("rm ") && (cmd.contains("-rf") || cmd.contains("-fr")) {
            let critical_paths = [" /", "/ ", "/*", " ~", "~/", " $home"];
            for path in &critical_paths {
                if cmd.contains(path) {
                    return RiskLevel::Critical;
                }
            }
        }

        if cmd.starts_with("mkfs") || cmd.starts_with("dd ") || cmd.starts_with("shred ") {
            return RiskLevel::Critical;
        }

        // --- High Risk: Escalation or network execution ---
        if cmd.starts_with("sudo ") || cmd.starts_with("su ") {
            return RiskLevel::High;
        }

        if (cmd.contains("curl") || cmd.contains("wget"))
            && (cmd.contains("| bash") || cmd.contains("| sh"))
        {
            return RiskLevel::High;
        }

        // --- Medium Risk: Modification/Deletion ---
        if cmd.starts_with("rm ") || cmd.starts_with("kill ") || cmd.starts_with("chmod ") {
            return RiskLevel::Medium;
        }

        // --- Low Risk: Dev tools ---
        let low_risk_prefixes = ["cargo ", "npm ", "git ", "pip ", "python ", "node "];
        for prefix in &low_risk_prefixes {
            if cmd.starts_with(prefix) {
                return RiskLevel::Low;
            }
        }

        // --- Safe: Read-only ---
        let safe_prefixes = [
            "ls ",
            "cat ",
            "grep ",
            "pwd",
            "echo ",
            "find ",
            "git status",
            "git log",
        ];
        for prefix in &safe_prefixes {
            if cmd.starts_with(prefix) {
                return RiskLevel::Safe;
            }
        }

        // Default to Low for unknown commands
        RiskLevel::Low
    }

    fn is_fork_bomb(cmd: &str) -> bool {
        let normalized: String = cmd.chars().filter(|c| !c.is_whitespace()).collect();
        normalized.contains(":(){:|:&};:") || normalized.contains(":(){:|:&}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_risk_levels() {
        assert_eq!(Guardian::classify_command("ls -la"), RiskLevel::Safe);
        assert_eq!(Guardian::classify_command("rm -rf /"), RiskLevel::Critical);
        assert_eq!(
            Guardian::classify_command("sudo apt update"),
            RiskLevel::High
        );
        assert_eq!(Guardian::classify_command("cargo build"), RiskLevel::Low);
    }
}
