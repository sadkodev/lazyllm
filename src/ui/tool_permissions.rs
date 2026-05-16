use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct ToolPermissions {
    always_allow: HashSet<String>,
    always_deny: HashSet<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionVerdict {
    Allow,
    Deny,
    Ask,
}

impl ToolPermissions {
    pub fn new() -> Self {
        Self {
            always_allow: HashSet::new(),
            always_deny: HashSet::new(),
        }
    }

    pub fn check(&self, tool_name: &str, risk_level: &crate::domain::security::RiskLevel) -> PermissionVerdict {
        use crate::domain::security::RiskLevel;
        if self.always_allow.contains(tool_name) {
            return PermissionVerdict::Allow;
        }
        if self.always_deny.contains(tool_name) {
            return PermissionVerdict::Deny;
        }
        match risk_level {
            RiskLevel::Safe | RiskLevel::Low => PermissionVerdict::Allow,
            RiskLevel::Medium | RiskLevel::High | RiskLevel::Critical => PermissionVerdict::Ask,
        }
    }

    pub fn allow_always(&mut self, tool_name: &str) {
        self.always_allow.insert(tool_name.to_string());
        self.always_deny.remove(tool_name);
    }

    pub fn deny_always(&mut self, tool_name: &str) {
        self.always_deny.insert(tool_name.to_string());
        self.always_allow.remove(tool_name);
    }

    pub fn allow_once(&self, tool_name: &str) -> PermissionVerdict {
        let _ = tool_name;
        PermissionVerdict::Allow
    }
}

impl Default for ToolPermissions {
    fn default() -> Self {
        Self::new()
    }
}
