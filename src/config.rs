use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub rules: RulesConfig,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct RulesConfig {
    pub raw_html: RawHtmlConfig,
    pub one_off_values: OneOffValuesConfig,
    pub raw_colors: RawColorsConfig,
    pub component_limits: ComponentLimitsConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RawHtmlConfig {
    pub enabled: bool,
    pub replacements: HashMap<String, String>,
}

impl Default for RawHtmlConfig {
    fn default() -> Self {
        let mut replacements = HashMap::new();
        replacements.insert("button".to_string(), "Button".to_string());
        replacements.insert("input".to_string(), "Input".to_string());
        replacements.insert("a".to_string(), "Link".to_string());
        Self {
            enabled: true,
            replacements,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct OneOffValuesConfig {
    pub enabled: bool,
    pub allow_arbitrary: bool,
    pub allowlist: Vec<String>,
}

impl Default for OneOffValuesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_arbitrary: false,
            allowlist: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RawColorsConfig {
    pub enabled: bool,
    pub allow_hex: bool,
}

impl Default for RawColorsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_hex: false,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ComponentLimitsConfig {
    pub enabled: bool,
    pub limits: Vec<ComponentLimit>,
}

impl Default for ComponentLimitsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            limits: vec![ComponentLimit {
                component: "Button".to_string(),
                prop_name: "variant".to_string(),
                prop_value: "primary".to_string(),
                max_per_component: 1,
            }],
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ComponentLimit {
    pub component: String,
    pub prop_name: String,
    pub prop_value: String,
    pub max_per_component: usize,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self, String> {
        let content = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read config {}: {}", path.display(), e))?;
        toml::from_str(&content)
            .map_err(|e| format!("Failed to parse config {}: {}", path.display(), e))
    }
}
