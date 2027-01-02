//! Bounded local RGB groups and scene snapshots.
use crate::ak820_rgb::LED_COUNT;
use crate::ak820_rgb_compositor::Scene;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_GROUPS: usize = 16;
pub(crate) const MAX_SCENES: usize = 12;
const VERSION: u8 = 1;

fn name(value: &str) -> Result<String, &'static str> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 48
        || value
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err("name must contain 1–48 bytes without control characters");
    }
    Ok(value.to_owned())
}
fn identity(value: &str) -> String {
    value.to_lowercase()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Group {
    name: String,
    leds: Vec<usize>,
}
impl Group {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
    pub(crate) fn leds(&self) -> &[usize] {
        &self.leds
    }
    fn validate(&self) -> Result<(), &'static str> {
        if name(&self.name)? != self.name
            || self.leds.is_empty()
            || self.leds.len() > LED_COUNT
            || self.leds.iter().any(|&i| i >= LED_COUNT)
            || self.leds.windows(2).any(|w| w[0] >= w[1])
        {
            return Err("invalid group");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedScene {
    name: String,
    preset: std::sync::Arc<str>,
    favorite: bool,
}
impl SavedScene {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
    pub(crate) fn favorite(&self) -> bool {
        self.favorite
    }
    pub(crate) fn scene(&self) -> Result<Scene, &'static str> {
        Scene::decode_preset(&self.preset)
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Library {
    version: u8,
    groups: Vec<Group>,
    scenes: Vec<SavedScene>,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            version: VERSION,
            groups: vec![],
            scenes: vec![],
        }
    }
}
/// One validated, decoded view for rendering. Only rebuild when the saved
/// library is replaced. No JSON parsing belongs on the animation path.
pub(crate) struct Contents {
    pub groups: Vec<Group>,
    pub scenes: Vec<(SavedScene, Scene)>,
}

impl Library {
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        self.contents().map(drop)
    }
    pub(crate) fn contents(&self) -> Result<Contents, &'static str> {
        if self.version != VERSION
            || self.groups.len() > MAX_GROUPS
            || self.scenes.len() > MAX_SCENES
        {
            return Err("unsupported or oversized library");
        }
        let mut names = std::collections::HashSet::new();
        for group in &self.groups {
            group.validate()?;
            if !names.insert(identity(&group.name)) {
                return Err("duplicate group name");
            }
        }
        names.clear();
        let mut scenes = Vec::with_capacity(self.scenes.len());
        for item in &self.scenes {
            if name(&item.name)? != item.name || !names.insert(identity(&item.name)) {
                return Err("invalid or duplicate scene name");
            }
            scenes.push((item.clone(), item.scene()?));
        }
        // Stable ordering inside each group keeps keyboard focus predictable.
        scenes.sort_by_key(|(item, _)| !item.favorite);
        Ok(Contents {
            groups: self.groups.clone(),
            scenes,
        })
    }
    pub(crate) fn add_group(&mut self, label: &str, leds: &[usize]) -> Result<(), &'static str> {
        self.validate()?;
        let group = Group {
            name: name(label)?,
            leds: leds.to_vec(),
        };
        group.validate()?;
        if self.groups.len() >= MAX_GROUPS
            || self
                .groups
                .iter()
                .any(|g| identity(&g.name) == identity(&group.name))
        {
            return Err("group name already exists or library is full");
        }
        self.groups.push(group);
        Ok(())
    }
    pub(crate) fn add_scene(&mut self, label: &str, scene: &Scene) -> Result<(), &'static str> {
        self.validate()?;
        let scene = SavedScene {
            name: name(label)?,
            preset: scene.encode_preset()?.into(),
            favorite: true,
        };
        if self.scenes.len() >= MAX_SCENES
            || self
                .scenes
                .iter()
                .any(|s| identity(&s.name) == identity(&scene.name))
        {
            return Err("scene name already exists or library is full");
        }
        self.scenes.push(scene);
        Ok(())
    }
    pub(crate) fn find_scene(&self, name: &str) -> Option<&SavedScene> {
        self.scenes.iter().find(|scene| scene.name == name)
    }
    pub(crate) fn update_scene(
        &mut self,
        expected: &SavedScene,
        scene: &Scene,
    ) -> Result<(), &'static str> {
        self.validate()?;
        let encoded = scene.encode_preset()?;
        let item = self
            .scenes
            .iter_mut()
            .find(|s| *s == expected)
            .ok_or("scene changed")?;
        item.preset = encoded.into();
        Ok(())
    }
    pub(crate) fn toggle_favorite(&mut self, expected: &SavedScene) -> Result<(), &'static str> {
        self.validate()?;
        let item = self
            .scenes
            .iter_mut()
            .find(|s| *s == expected)
            .ok_or("scene changed")?;
        item.favorite = !item.favorite;
        Ok(())
    }
    pub(crate) fn remove_scene(&mut self, expected: &SavedScene) -> Result<(), &'static str> {
        self.validate()?;
        let i = self
            .scenes
            .iter()
            .position(|s| s == expected)
            .ok_or("scene changed")?;
        self.scenes.remove(i);
        Ok(())
    }
    pub(crate) fn remove_group(&mut self, expected: &Group) -> Result<(), &'static str> {
        self.validate()?;
        let i = self
            .groups
            .iter()
            .position(|g| g == expected)
            .ok_or("group changed")?;
        self.groups.remove(i);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_invalid_and_duplicate_names_and_masks() {
        let mut lib = Library::default();
        assert!(lib.add_group("  ", &[1]).is_err());
        assert!(lib.add_group("a", &[2, 1]).is_err());
        assert!(lib.add_group("a", &[1, 1]).is_err());
        assert!(lib.add_group("a", &[LED_COUNT]).is_err());
        lib.add_group(" A ", &[1, 2]).unwrap();
        assert!(lib.add_group("a", &[3]).is_err());
        assert!(lib.add_scene(&"ё".repeat(25), &Scene::default()).is_err());
    }
    #[test]
    fn rejects_malformed_and_future_data() {
        for json in [
            r#"{"version":2,"groups":[],"scenes":[]}"#,
            r#"{"version":1,"groups":[],"scenes":[],"extra":1}"#,
            r#"{"version":1,"groups":[],"scenes":[{"name":"x","preset":"{}","favorite":true}]}"#,
        ] {
            match serde_json::from_str::<Library>(json) {
                Ok(l) => assert!(l.validate().is_err()),
                Err(_) => {}
            }
        }
    }
    #[test]
    fn stale_confirmation_does_not_remove_replacement() {
        let mut lib = Library::default();
        lib.add_scene("test", &Scene::default()).unwrap();
        let old = lib.contents().unwrap().scenes[0].0.clone();
        lib.toggle_favorite(&old).unwrap();
        assert!(lib.remove_scene(&old).is_err());
        assert_eq!(lib.contents().unwrap().scenes.len(), 1);
    }
    #[test]
    fn favorites_keep_their_relative_order_and_never_rename_the_original() {
        let mut lib = Library::default();
        for name in ["Dusk", "Morning", "Night"] {
            lib.add_scene(name, &Scene::default()).unwrap();
        }
        let first = lib.scenes[0].clone();
        lib.toggle_favorite(&first).unwrap();
        let contents = lib.contents().unwrap();
        assert_eq!(
            contents
                .scenes
                .iter()
                .map(|(s, _)| s.name())
                .collect::<Vec<_>>(),
            ["Morning", "Night", "Dusk"]
        );
        assert_eq!(lib.scenes[0].name(), "Dusk");
    }

    #[test]
    fn bounds_and_roundtrip() {
        let mut lib = Library::default();
        for i in 0..MAX_GROUPS {
            lib.add_group(&format!("g{i}"), &[i]).unwrap();
        }
        assert!(lib.add_group("extra", &[1]).is_err());
        for i in 0..MAX_SCENES {
            lib.add_scene(&format!("s{i}"), &Scene::default()).unwrap();
        }
        assert!(lib.add_scene("extra", &Scene::default()).is_err());
        let copy: Library = serde_json::from_str(&serde_json::to_string(&lib).unwrap()).unwrap();
        assert_eq!(copy, lib);
        copy.validate().unwrap();
    }
}
