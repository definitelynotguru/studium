#![forbid(unsafe_code)]

//! External-process plugin seam: plugins are directories holding a
//! `plugin.json` manifest and an executable entry point. The host serializes
//! hook payloads as JSON on stdin and reads mutation operations as JSON on
//! stdout, so plugins can be written in any language without linking Rust.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use studium_core::ItemId;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    #[serde(default)]
    pub version: String,
    /// Program plus arguments, e.g. `["python3", "plugin.py"]`. Relative
    /// arguments resolve against the plugin directory.
    pub command: Vec<String>,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(skip)]
    pub directory: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginItemPayload {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub fields: std::collections::BTreeMap<String, String>,
    pub creators: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginRequest {
    pub hook: String,
    pub items: Vec<PluginItemPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginOperation {
    pub op: String,
    #[serde(default)]
    pub item_id: String,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSectionItem {
    pub title: String,
    #[serde(default)]
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PluginResponse {
    #[serde(default)]
    pub operations: Vec<PluginOperation>,
    #[serde(default)]
    pub message: Option<String>,
    /// Read-only rows a plugin contributes to its sidebar section when
    /// invoked with the `section` hook.
    #[serde(default)]
    pub section_items: Vec<PluginSectionItem>,
}

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid manifest: {0}")]
    Manifest(String),
    #[error("plugin exited with status {0}: {1}")]
    Exit(i32, String),
    #[error("invalid response: {0}")]
    Response(#[from] serde_json::Error),
}

/// Discovers plugins in `dir`: every subdirectory holding a valid
/// `plugin.json` with at least one command entry.
pub fn discover_plugins(dir: &Path) -> Vec<PluginManifest> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut plugins = Vec::new();
    for entry in entries.flatten() {
        let directory = entry.path();
        if !directory.is_dir() {
            continue;
        }
        let manifest_path = directory.join("plugin.json");
        let Ok(text) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(mut manifest) = serde_json::from_str::<PluginManifest>(&text) else {
            continue;
        };
        if manifest.command.is_empty() {
            continue;
        }
        manifest.directory = directory;
        plugins.push(manifest);
    }
    plugins.sort_by(|a, b| a.name.cmp(&b.name));
    plugins
}

/// Runs a plugin hook synchronously: the request JSON lands on stdin, the
/// response JSON is parsed from stdout.
pub fn invoke_plugin(
    manifest: &PluginManifest,
    request: &PluginRequest,
) -> Result<PluginResponse, PluginError> {
    let mut command = manifest.command.clone();
    for part in command.iter_mut().skip(1) {
        if !Path::new(part.as_str()).is_absolute() && part.contains(std::path::MAIN_SEPARATOR)
            || part.ends_with(".py")
            || part.ends_with(".sh")
            || part.ends_with(".js")
        {
            *part = manifest
                .directory
                .join(part.as_str())
                .to_string_lossy()
                .into_owned();
        }
    }
    let mut child = std::process::Command::new(&command[0])
        .args(&command[1..])
        .current_dir(&manifest.directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let payload = serde_json::to_vec(request)?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(&payload);
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(PluginError::Exit(
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(400)
                .collect(),
        ));
    }
    let response: PluginResponse = serde_json::from_slice(&output.stdout)?;
    Ok(response)
}

/// Validated operation ready for typed application: malformed item ids and
/// unknown operations drop out here instead of reaching the store.
pub enum ValidatedOperation {
    SetField {
        item_id: ItemId,
        field: String,
        value: String,
    },
    AddTag {
        item_id: ItemId,
        tag: String,
    },
    RemoveTag {
        item_id: ItemId,
        tag: String,
    },
}

pub fn validate_operations(response: &PluginResponse) -> Vec<ValidatedOperation> {
    let mut validated = Vec::new();
    for operation in &response.operations {
        let Ok(item_id) = ItemId::parse(&operation.item_id) else {
            continue;
        };
        match operation.op.as_str() {
            "setField" if !operation.field.is_empty() => {
                validated.push(ValidatedOperation::SetField {
                    item_id,
                    field: operation.field.clone(),
                    value: operation.value.clone(),
                })
            }
            "addTag" if !operation.tag.is_empty() => validated.push(ValidatedOperation::AddTag {
                item_id,
                tag: operation.tag.clone(),
            }),
            "removeTag" if !operation.tag.is_empty() => {
                validated.push(ValidatedOperation::RemoveTag {
                    item_id,
                    tag: operation.tag.clone(),
                })
            }
            _ => {}
        }
    }
    validated
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_reads_valid_manifests_only() {
        let dir = std::env::temp_dir().join(format!("studium-plugin-test-{}", std::process::id()));
        let plugin_dir = dir.join("uppercase-doi");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"name":"DOI Uppercase","version":"1.0.0","command":["python3","plugin.py"],"hooks":["item"]}"#,
        )
        .unwrap();
        let broken = dir.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("plugin.json"), "not json").unwrap();

        let plugins = discover_plugins(&dir);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].name, "DOI Uppercase");
        assert!(plugins[0].hooks.contains(&"item".to_owned()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invocation_round_trips_operations() {
        let dir =
            std::env::temp_dir().join(format!("studium-plugin-invoke-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("plugin.py"),
            r#"import json, sys
request = json.load(sys.stdin)
ops = []
for item in request["items"]:
    doi = item["fields"].get("DOI", "")
    if doi:
        ops.append({"op": "setField", "item_id": item["id"], "field": "DOI", "value": doi.upper()})
    ops.append({"op": "addTag", "item_id": item["id"], "tag": "plugin-tagged"})
print(json.dumps({"operations": ops, "message": "done"}))
"#,
        )
        .unwrap();
        let manifest = PluginManifest {
            name: "test".into(),
            version: "1".into(),
            command: vec!["python3".into(), "plugin.py".into()],
            hooks: vec!["item".into()],
            directory: dir.clone(),
        };
        let request = PluginRequest {
            hook: "item".into(),
            items: vec![PluginItemPayload {
                id: studium_core::ItemId::new().to_string(),
                kind: "journalArticle".into(),
                title: "Test".into(),
                fields: [("DOI".to_owned(), "10.1/abc".to_owned())]
                    .into_iter()
                    .collect(),
                creators: vec![],
                tags: vec![],
            }],
        };
        let response = invoke_plugin(&manifest, &request).unwrap();
        assert_eq!(response.operations.len(), 2);
        assert_eq!(response.message.as_deref(), Some("done"));
        let validated = validate_operations(&response);
        assert_eq!(validated.len(), 2);
        match &validated[0] {
            ValidatedOperation::SetField { value, .. } => assert_eq!(value, "10.1/ABC"),
            _ => panic!("expected setField"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
