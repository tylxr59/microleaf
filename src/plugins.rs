//! Nanoleaf motion plugins and their options.
//!
//! The controller reports installed plugins (uuid/name/type/description) via
//! `requestPlugins`, but not their option schemas, so option sets come from
//! saved effects using the plugin, falling back to documented defaults.

use std::collections::BTreeMap;

use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Int,
    Float,
    Bool,
    Choice,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OptionSpec {
    pub label: String,
    pub kind: OptionKind,
    pub min: f64,
    pub max: f64,
    pub choices: Vec<String>,
    pub hint: &'static str,
}

impl OptionSpec {
    fn new(label: &str, kind: OptionKind, min: f64, max: f64, hint: &'static str) -> Self {
        OptionSpec { label: label.into(), kind, min, max, choices: Vec::new(), hint }
    }

    fn choice(label: &str, choices: &[&str]) -> Self {
        OptionSpec {
            choices: choices.iter().map(|s| s.to_string()).collect(),
            ..Self::new(label, OptionKind::Choice, 0.0, 0.0, "")
        }
    }
}

/// Default value for a known option name.
fn default_value(name: &str) -> Value {
    match name {
        "transTime" => json!(20),
        "delayTime" => json!(10),
        "linDirection" => json!("right"),
        "rotDirection" => json!("cw"),
        "radialDirection" => json!("out"),
        "loop" => json!(true),
        "nColorsPerFrame" => json!(2),
        "mainColorProb" => json!(80.0),
        _ => Value::Null,
    }
}

/// UI metadata for an option, inferred from its value if unknown.
pub fn spec_for(name: &str, value: &Value) -> OptionSpec {
    use OptionKind::*;
    match name {
        "transTime" => OptionSpec::new("Transition time", Int, 1.0, 600.0, "tenths of a second"),
        "delayTime" => OptionSpec::new("Hold time", Int, 0.0, 600.0, "tenths of a second"),
        "linDirection" => OptionSpec::choice("Direction", &["left", "right", "up", "down"]),
        "rotDirection" => OptionSpec::choice("Rotation", &["cw", "ccw"]),
        "radialDirection" => OptionSpec::choice("Radial direction", &["in", "out"]),
        "loop" => OptionSpec::new("Loop", Bool, 0.0, 0.0, ""),
        "nColorsPerFrame" => OptionSpec::new("Colors on screen", Int, 1.0, 50.0, ""),
        "mainColorProb" => OptionSpec::new("Main color share", Float, 0.0, 100.0, "percent"),
        _ => match value {
            Value::Bool(_) => OptionSpec::new(name, Bool, 0.0, 0.0, ""),
            Value::Number(n) if n.is_f64() => OptionSpec::new(name, Float, 0.0, 1000.0, ""),
            Value::Number(_) => OptionSpec::new(name, Int, 0.0, 1000.0, ""),
            other => OptionSpec {
                choices: vec![other.as_str().map(str::to_string).unwrap_or_else(|| other.to_string())],
                ..OptionSpec::new(name, Choice, 0.0, 0.0, "")
            },
        },
    }
}

/// Documented option sets for the stock color plugins.
fn default_option_names(uuid: &str) -> &'static [&'static str] {
    match uuid {
        "027842e4-e1d6-4a4c-a731-be74a1ebd4cf" => &["transTime", "delayTime", "linDirection", "loop"], // Flow
        "6970681a-20b5-4c5e-8813-bdaebc4ee4fa" => &["transTime", "linDirection", "loop", "nColorsPerFrame"], // Wheel
        "713518c1-d560-47db-8991-de780af71d1e" => &["transTime", "delayTime", "loop"],                 // Burst
        "b3fd723a-aae8-4c99-bf2b-087159e0ef53" => &["transTime", "delayTime", "loop"],                 // Fade
        "ba632d3e-9c2b-4413-a965-510c839b3f71" => &["transTime", "delayTime"],                         // Random
        "70b7c636-6bf8-491f-89c1-f4103508d642" => &["transTime", "delayTime", "mainColorProb"],        // Highlight
        _ => &[],
    }
}

fn default_options(uuid: &str) -> Vec<Value> {
    default_option_names(uuid).iter().map(|n| json!({ "name": n, "value": default_value(n) })).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    pub uuid: String,
    pub name: String,
    /// "color" or "rhythm".
    pub kind: String,
    pub description: String,
    /// [{"name": .., "value": ..}]
    pub options: Vec<Value>,
}

impl PluginInfo {
    pub fn is_rhythm(&self) -> bool {
        self.kind == "rhythm"
    }
}

/// Merge plugins reported by the device with ones seen in saved effects.
pub fn catalog(device_plugins: &[Value], effects: &[Value]) -> Vec<PluginInfo> {
    let mut templates: BTreeMap<String, &Value> = BTreeMap::new();
    for e in effects {
        if e["animType"] == "plugin"
            && let Some(uuid) = e["pluginUuid"].as_str()
        {
            templates.entry(uuid.to_string()).or_insert(e);
        }
    }
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut out: BTreeMap<String, PluginInfo> = BTreeMap::new();
    for p in device_plugins {
        let Some(uuid) = p["uuid"].as_str() else { continue };
        let name = p["name"].as_str().map(str::to_string).unwrap_or_else(|| uuid.chars().take(8).collect());
        let kind = p["type"].as_str().unwrap_or("color").to_string();
        out.insert(
            uuid.into(),
            PluginInfo { uuid: uuid.into(), name, kind, description: s(&p["description"]), options: vec![] },
        );
    }
    for (uuid, eff) in &templates {
        out.entry(uuid.clone()).or_insert_with(|| PluginInfo {
            uuid: uuid.clone(),
            name: uuid.chars().take(8).collect(),
            kind: eff["pluginType"].as_str().unwrap_or("color").to_string(),
            description: String::new(),
            options: vec![],
        });
    }
    let mut list: Vec<PluginInfo> = out
        .into_values()
        .map(|mut info| {
            info.options = templates
                .get(&info.uuid)
                .and_then(|t| t["pluginOptions"].as_array().cloned())
                .filter(|o| !o.is_empty())
                .unwrap_or_else(|| default_options(&info.uuid));
            info
        })
        .collect();
    list.sort_by_key(|p| (p.is_rhythm(), p.name.to_lowercase()));
    list
}

pub fn new_plugin_effect(name: &str, plugin: &PluginInfo, palette: Vec<Value>, options: Vec<Value>) -> Value {
    json!({
        "animName": name,
        "animType": "plugin",
        "colorType": "HSB",
        "palette": palette,
        "pluginType": plugin.kind,
        "pluginUuid": plugin.uuid,
        "pluginOptions": options,
        "version": "2.0",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_merges_device_and_templates() {
        let device = vec![
            json!({"uuid": "6970681a-20b5-4c5e-8813-bdaebc4ee4fa", "name": "Wheel", "type": "color"}),
            json!({"uuid": "aaaa", "name": "Beats", "type": "rhythm"}),
            json!({"uuid": "b3fd723a-aae8-4c99-bf2b-087159e0ef53", "name": "Fade", "type": "color"}),
        ];
        let effects = vec![json!({
            "animType": "plugin", "pluginUuid": "6970681a-20b5-4c5e-8813-bdaebc4ee4fa",
            "pluginOptions": [{"name": "nColorsPerFrame", "value": 3}]
        })];
        let cat = catalog(&device, &effects);
        let names: Vec<_> = cat.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Fade", "Wheel", "Beats"], "color first, then rhythm, alphabetical");
        assert_eq!(cat[1].options, vec![json!({"name": "nColorsPerFrame", "value": 3})], "template options win");
        assert_eq!(cat[0].options.len(), 3, "documented defaults for Fade");
    }

    #[test]
    fn unknown_options_inferred() {
        assert_eq!(spec_for("x", &json!(true)).kind, OptionKind::Bool);
        assert_eq!(spec_for("x", &json!(1.5)).kind, OptionKind::Float);
        assert_eq!(spec_for("x", &json!(3)).kind, OptionKind::Int);
        assert_eq!(spec_for("x", &json!("abc")).choices, vec!["abc".to_string()]);
    }
}
