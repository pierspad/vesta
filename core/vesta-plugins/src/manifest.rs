use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginExtension {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub label: String,
}

/// Manifest definition for a Vesta plugin (`vesta-plugin.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub api_version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<PluginExtension>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub long_description: Option<String>,
    #[serde(default)]
    pub readme: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub repository: Option<String>,
    pub entry: PluginEntry,
    #[serde(default)]
    pub permissions: PluginPermissions,
    #[serde(default)]
    pub tab: Option<PluginTab>,
    #[serde(default)]
    pub settings: Option<Vec<PluginSettingField>>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct PluginPermissions {
    #[serde(default)]
    pub scopes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawPermissions {
    List(Vec<String>),
    Object {
        #[serde(default)]
        scopes: Vec<String>,
    },
}

impl<'de> Deserialize<'de> for PluginPermissions {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = RawPermissions::deserialize(deserializer)?;
        match raw {
            RawPermissions::List(list) => {
                // Ignore legacy shared-credential permission tokens so old manifests
                // do not surface bogus permission scopes.
                let scopes = list
                    .into_iter()
                    .filter(|item| {
                        !item.starts_with("sharedCredential:")
                            && !item.starts_with("shared_credential:")
                            && !item.starts_with("sharedCredentials:")
                            && !item.starts_with("shared:")
                    })
                    .collect();
                Ok(PluginPermissions { scopes })
            }
            RawPermissions::Object { scopes } => Ok(PluginPermissions { scopes }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginEntry {
    pub command: Vec<String>,
    #[serde(default)]
    pub os: Option<HashMap<String, Vec<String>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginTab {
    pub title: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_screen: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PluginSettingField {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub field_type: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub default_value: Option<serde_json::Value>,
    #[serde(default)]
    pub hint: Option<serde_json::Value>,
    #[serde(default)]
    pub help_text: Option<String>,
    #[serde(default)]
    pub link: Option<serde_json::Value>,
    #[serde(default)]
    pub expert_only: Option<bool>,
}

fn validate_icon_path(icon: &str) -> Result<(), String> {
    let trimmed = icon.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.starts_with("data:image/")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("http://")
    {
        return Ok(());
    }
    if trimmed.contains("..") || trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return Err(format!(
            "Icon path '{icon}' cannot contain '..' or start with '/' or '\\'"
        ));
    }
    if trimmed.len() >= 2
        && trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && trimmed.chars().nth(1) == Some(':')
    {
        return Err(format!("Icon path '{icon}' cannot be an absolute path"));
    }
    Ok(())
}

pub fn normalize_plugin_scopes(
    plugin_id: &str,
    raw_scopes: &[String],
) -> Result<Vec<String>, String> {
    let mut normalized = Vec::new();
    for raw in raw_scopes {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(format!(
                "Plugin '{plugin_id}' declares an empty permission scope"
            ));
        }
        let lower = trimmed.to_ascii_lowercase();
        let canonical = match lower.as_str() {
            "flashcards:read" => "flashcards:read",
            "network" => "network",
            "filesystem:downloads" => "filesystem:downloads",
            "vesta:cli" => "vesta:cli",
            scope
                if scope.strip_prefix("vesta:cli:").is_some_and(|command| {
                    crate::runtime::ALLOWED_PLUGIN_CLI_COMMANDS.contains(&command)
                }) =>
            {
                scope
            }
            _ => {
                return Err(format!(
                    "Plugin '{plugin_id}' declares unsupported permission scope '{trimmed}'"
                ));
            }
        };
        if !normalized.iter().any(|existing| existing == canonical) {
            normalized.push(canonical.to_string());
        }
    }
    Ok(normalized)
}

impl PluginManifest {
    /// Validates the manifest fields and ensures security constraints.
    pub fn validate(&self) -> Result<(), String> {
        // Validate ID: alphanumeric, hyphen, underscore only. No path separators or dots.
        if self.id.is_empty() {
            return Err("Plugin ID cannot be empty".to_string());
        }
        if self.id.len() > 64 {
            return Err("Plugin ID must be 64 characters or fewer".to_string());
        }
        if !self
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!(
                "Invalid plugin ID '{}': only alphanumeric characters, hyphens, and underscores are allowed",
                self.id
            ));
        }

        // Validate name
        if self.name.trim().is_empty() {
            return Err("Plugin name cannot be empty".to_string());
        }
        if self.name.len() > 100 {
            return Err("Plugin name must be 100 characters or fewer".to_string());
        }

        // Validate version
        if self.version.trim().is_empty() {
            return Err("Plugin version cannot be empty".to_string());
        }

        // Validate API version
        if self.api_version != 1 {
            return Err(format!(
                "Unsupported plugin apiVersion {}. Only apiVersion 1 is supported in this Vesta release.",
                self.api_version
            ));
        }

        // Validate entry command
        if self.entry.command.is_empty() {
            return Err("Plugin entry command must specify at least an executable".to_string());
        }

        // Validate tab title if tab is declared
        if let Some(tab) = &self.tab
            && tab.title.trim().is_empty()
        {
            return Err("Plugin tab title cannot be empty".to_string());
        }

        // Validate custom icon paths if declared
        if let Some(icon) = &self.icon {
            validate_icon_path(icon)?;
        }
        if let Some(tab) = &self.tab
            && let Some(icon) = &tab.icon
        {
            validate_icon_path(icon)?;
        }

        // Validate permission scopes
        let scopes = normalize_plugin_scopes(&self.id, &self.permissions.scopes)?;
        let mut ids = std::collections::HashSet::new();
        for ext in &self.extensions {
            if !matches!(
                ext.kind.as_str(),
                "flashcards.filter"
                    | "flashcards.panel"
                    | "synchronize.panel"
                    | "translate.panel"
                    | "transcribe.panel"
            ) {
                return Err(format!("Unsupported extension type '{}'", ext.kind));
            }
            if ext.id.is_empty()
                || ext.id.len() > 64
                || !ext
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                || !ids.insert(&ext.id)
                || ext.label.trim().is_empty()
                || ext.label.len() > 100
            {
                return Err(format!(
                    "Invalid or duplicate plugin extension '{}'",
                    ext.id
                ));
            }
            if ext.kind == "flashcards.filter" && !scopes.iter().any(|s| s == "flashcards:read") {
                return Err("Flashcard filters require the flashcards:read scope".into());
            }
        }

        Ok(())
    }

    /// Resolves the command to execute for the current operating system.
    pub fn resolve_command(&self) -> Vec<String> {
        let os_key = if cfg!(target_os = "windows") {
            "windows"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        };

        if let Some(os_map) = &self.entry.os
            && let Some(cmd) = os_map.get(os_key)
            && !cmd.is_empty()
        {
            return cmd.clone();
        }

        self.entry.command.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_valid_manifest() {
        let json = r#"{
            "id": "my-plugin_1",
            "name": "My Plugin",
            "version": "0.1.0",
            "apiVersion": 1,
            "description": "A test plugin",
            "entry": {
                "command": ["python3", "main.py"],
                "os": {
                    "windows": ["python.exe", "main.py"]
                }
            },
            "permissions": ["network", "filesystem:downloads"],
            "tab": {
                "title": "Test Tab",
                "icon": "film"
            }
        }"#;

        let manifest: PluginManifest = serde_json::from_str(json).expect("deserialize failed");
        assert_eq!(manifest.id, "my-plugin_1");
        assert_eq!(manifest.api_version, 1);
        assert_eq!(manifest.permissions.scopes.len(), 2);
        assert!(manifest.validate().is_ok());

        #[cfg(target_os = "windows")]
        assert_eq!(manifest.resolve_command(), vec!["python.exe", "main.py"]);
        #[cfg(not(target_os = "windows"))]
        assert_eq!(manifest.resolve_command(), vec!["python3", "main.py"]);
    }

    #[test]
    fn test_invalid_id() {
        let mut manifest = PluginManifest {
            id: "../escape".to_string(),
            name: "Bad".to_string(),
            version: "1.0.0".to_string(),
            api_version: 1,
            extensions: vec![],
            description: None,
            long_description: None,
            readme: None,
            icon: None,
            author: None,
            homepage: None,
            repository: None,
            entry: PluginEntry {
                command: vec!["echo".to_string()],
                os: None,
            },
            permissions: PluginPermissions::default(),
            tab: None,
            settings: None,
        };
        assert!(manifest.validate().is_err());

        manifest.id = "bad id with spaces".to_string();
        assert!(manifest.validate().is_err());

        manifest.id = "bad/slash".to_string();
        assert!(manifest.validate().is_err());

        manifest.id = "".to_string();
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn test_invalid_api_version() {
        let manifest = PluginManifest {
            id: "good-id".to_string(),
            name: "Good".to_string(),
            version: "1.0.0".to_string(),
            api_version: 2,
            extensions: vec![],
            description: None,
            long_description: None,
            readme: None,
            icon: None,
            author: None,
            homepage: None,
            repository: None,
            entry: PluginEntry {
                command: vec!["echo".to_string()],
                os: None,
            },
            permissions: PluginPermissions::default(),
            tab: None,
            settings: None,
        };
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn test_empty_command() {
        let manifest = PluginManifest {
            id: "good-id".to_string(),
            name: "Good".to_string(),
            version: "1.0.0".to_string(),
            api_version: 1,
            extensions: vec![],
            description: None,
            long_description: None,
            readme: None,
            icon: None,
            author: None,
            homepage: None,
            repository: None,
            entry: PluginEntry {
                command: vec![],
                os: None,
            },
            permissions: PluginPermissions::default(),
            tab: None,
            settings: None,
        };
        assert!(manifest.validate().is_err());
    }

    #[test]
    fn test_icon_validation() {
        let mut manifest = PluginManifest {
            id: "icon-test".to_string(),
            name: "Icon Test".to_string(),
            version: "1.0.0".to_string(),
            api_version: 1,
            extensions: vec![],
            description: None,
            long_description: None,
            readme: None,
            icon: Some("icon.svg".to_string()),
            author: None,
            homepage: None,
            repository: None,
            entry: PluginEntry {
                command: vec!["echo".to_string()],
                os: None,
            },
            permissions: PluginPermissions::default(),
            tab: None,
            settings: None,
        };
        assert!(manifest.validate().is_ok());

        // Relative paths and remote URLs are ok
        manifest.icon = Some("assets/logo.png".to_string());
        assert!(manifest.validate().is_ok());
        manifest.icon = Some("data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=".to_string());
        assert!(manifest.validate().is_ok());
        manifest.icon = Some("https://example.com/icon.png".to_string());
        assert!(manifest.validate().is_ok());

        // Traversal is rejected
        manifest.icon = Some("../evil.png".to_string());
        assert!(manifest.validate().is_err());
        manifest.icon = Some("assets/../../etc/passwd".to_string());
        assert!(manifest.validate().is_err());

        // Absolute paths are rejected
        manifest.icon = Some("/root/icon.png".to_string());
        assert!(manifest.validate().is_err());
        manifest.icon = Some("\\windows\\icon.png".to_string());
        assert!(manifest.validate().is_err());
        manifest.icon = Some("C:\\icon.png".to_string());
        assert!(manifest.validate().is_err());

        // Tab icon follows same rules
        manifest.icon = None;
        manifest.tab = Some(PluginTab {
            title: "Test".to_string(),
            icon: Some("../evil.svg".to_string()),
            settings_screen: None,
        });
        assert!(manifest.validate().is_err());

        manifest.tab = Some(PluginTab {
            title: "Test".to_string(),
            icon: Some("puzzle".to_string()),
            settings_screen: None,
        });
        assert!(manifest.validate().is_ok());
    }

    #[test]
    fn test_legacy_shared_credentials_manifest_parses_cleanly() {
        let object_perms_json = r#"{
            "id": "cred-plugin",
            "name": "Cred Plugin",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": {
                "command": ["python3", "main.py"]
            },
            "permissions": {
                "scopes": ["network"],
                "sharedCredentials": ["tmdb_api_key"]
            },
            "sharedCredentials": [
                "opensubtitles_api_key",
                { "id": "imdb_id", "label": "IMDb Key" }
            ]
        }"#;

        let manifest: PluginManifest =
            serde_json::from_str(object_perms_json).expect("object permissions deserialize failed");
        assert_eq!(manifest.permissions.scopes, vec!["network"]);
        assert!(manifest.validate().is_ok());

        let list_perms_json = r#"{
            "id": "cred-plugin-list",
            "name": "Cred Plugin List",
            "version": "1.0.0",
            "apiVersion": 1,
            "entry": {
                "command": ["python3", "main.py"]
            },
            "permissions": [
                "network",
                "sharedCredential:tmdb_api_key",
                "shared_credential:legacy_key",
                "sharedCredentials:another_key",
                "shared:short_key",
                "filesystem:downloads"
            ],
            "sharedCredentials": ["opensubtitles_api_key"]
        }"#;

        let list_manifest: PluginManifest =
            serde_json::from_str(list_perms_json).expect("list permissions deserialize failed");
        assert_eq!(
            list_manifest.permissions.scopes,
            vec!["network", "filesystem:downloads"]
        );
        assert!(list_manifest.validate().is_ok());
    }

    #[test]
    fn test_validate_rejects_unknown_or_empty_permission_scopes() {
        let mut manifest = PluginManifest {
            id: "scope-test".to_string(),
            name: "Scope Test".to_string(),
            version: "1.0.0".to_string(),
            api_version: 1,
            extensions: vec![],
            description: None,
            long_description: None,
            readme: None,
            icon: None,
            author: None,
            homepage: None,
            repository: None,
            entry: PluginEntry {
                command: vec!["python3".to_string(), "main.py".to_string()],
                os: None,
            },
            permissions: PluginPermissions {
                scopes: vec![
                    "Network".to_string(),
                    "filesystem:downloads".to_string(),
                    "VESTA:CLI".to_string(),
                ],
            },
            tab: None,
            settings: None,
        };
        assert!(manifest.validate().is_ok());

        for bad_scope in ["shell:exec", "filesystem:root", "   ", "admin"] {
            manifest.permissions.scopes = vec![bad_scope.to_string()];
            assert!(
                manifest.validate().is_err(),
                "expected validate() to reject scope {bad_scope:?}"
            );
        }
    }
}
