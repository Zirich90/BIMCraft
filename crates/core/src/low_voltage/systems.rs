//! Design profiles for explicitly classified low-voltage lines.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    Sps,
    SoueLight,
    SoueSound,
    SoueVoice,
    Sot,
    Skud,
    Ots,
    Mgn,
    Sks,
}

impl System {
    pub const ALL: [Self; 8] = [Self::Sps, Self::SoueLight, Self::SoueSound, Self::SoueVoice, Self::Sot, Self::Skud, Self::Ots, Self::Mgn];

    pub const fn code(self) -> &'static str {
        match self {
            Self::Sps => "sps",
            Self::SoueLight => "soue_light",
            Self::SoueSound => "soue_sound",
            Self::SoueVoice => "soue_voice",
            Self::Sot => "sot",
            Self::Skud => "skud",
            Self::Ots => "ots",
            Self::Mgn => "mgn",
            Self::Sks => "sks",
        }
    }

    pub const fn section(self) -> &'static str {
        match self {
            Self::SoueLight | Self::SoueSound | Self::SoueVoice => "soue",
            _ => self.code(),
        }
    }

    pub const fn mark_prefix(self) -> &'static str {
        match self {
            Self::Sps => "SPS-",
            Self::SoueLight => "SL-",
            Self::SoueSound => "SS-",
            Self::SoueVoice => "SV-",
            Self::Sot => "SOT-",
            Self::Skud => "SKUD-",
            Self::Ots => "OTS-",
            Self::Mgn => "MGN-",
            Self::Sks => "SKS-",
        }
    }

    pub(crate) const fn ugo_color(self) -> Option<[u8; 3]> {
        match self {
            Self::Sps => Some([196, 25, 34]),
            Self::SoueVoice => Some([130, 58, 126]),
            Self::SoueLight | Self::SoueSound => Some([0, 119, 62]),
            _ => None,
        }
    }

    pub const fn requires_okl(self) -> bool {
        matches!(self, Self::Sps | Self::SoueLight | Self::SoueSound | Self::SoueVoice | Self::Mgn)
    }

    pub fn named(name: &str) -> Option<Self> {
        match name.trim().to_lowercase().as_str() {
            "sps" | "спс" => Some(Self::Sps),
            "soue_light" | "соуэ свет" => Some(Self::SoueLight),
            "soue_sound" | "соуэ звук" => Some(Self::SoueSound),
            "soue_voice" | "соуэ речь" => Some(Self::SoueVoice),
            "sot" | "сот" => Some(Self::Sot),
            "skud" | "скуд" => Some(Self::Skud),
            "ots" | "отс" => Some(Self::Ots),
            "mgn" | "мгн" => Some(Self::Mgn),
            "sks" | "скс" => Some(Self::Sks),
            _ => None,
        }
    }
}

pub(super) fn param(value: &serde_json::Value) -> Result<Option<System>, String> {
    serde_json::from_value(value.clone())
        .map_err(|_| "profile must be sps, soue_light, soue_sound, soue_voice, sot, skud, ots, mgn, sks or null".into())
}

pub(crate) fn allows_compartment(systems: &[String], wire: &str, profile: Option<System>) -> bool {
    systems.is_empty()
        || match profile {
            Some(profile) => systems.iter().any(|name| {
                System::named(name) == Some(profile)
                    || section_for_name(name) == profile.section() && profile.section() == "soue" && System::named(name).is_none()
            }),
            None => {
                systems.iter().any(|name| name == wire)
                    || System::named(wire).is_some_and(|profile| allows_compartment(systems, wire, Some(profile)))
            }
        }
}

pub(super) fn section_for_name(name: &str) -> &str {
    if name.eq_ignore_ascii_case("soue") || name.trim().to_lowercase() == "соуэ" {
        "soue"
    } else {
        match System::named(name) {
            Some(profile) => profile.section(),
            None => name,
        }
    }
}

pub(crate) fn plan_ugo_colors(m: &crate::model::Model) -> std::collections::BTreeMap<crate::ids::Guid, crate::render::Rgb> {
    use crate::{model::Element, render::Rgb};
    let mut assigned = std::collections::BTreeMap::new();
    for element in m.elements.values() {
        let Element::ElectricalLine(line) = element else { continue };
        let profile = line.system_profile();
        let Some([r, g, b]) = line.ugo_color.or_else(|| profile.and_then(System::ugo_color)) else { continue };
        let profile_order = match profile {
            Some(System::Sps) => 0,
            Some(System::SoueVoice) => 1,
            Some(System::SoueLight | System::SoueSound) => 2,
            _ => 3,
        };
        let priority = (line.ugo_color.is_none(), profile_order);
        for id in line.members().chain(line.isolators.iter().copied()) {
            let entry = assigned.entry(id).or_insert((priority, Rgb(r, g, b)));
            if priority < entry.0 {
                *entry = (priority, Rgb(r, g, b));
            }
        }
    }
    assigned.into_iter().map(|(id, (_, color))| (id, color)).collect()
}

pub(crate) fn unassigned_ugo_color(category: crate::family::Category) -> Option<crate::render::Rgb> {
    use crate::{family::Category, render::Rgb};
    let profile = match category {
        Category::AlarmPanel | Category::SmokeDetector | Category::HeatDetector | Category::CallPoint => System::Sps,
        Category::Speaker => System::SoueVoice,
        Category::Sounder | Category::ExitSign => System::SoueSound,
        _ => return None,
    };
    profile.ugo_color().map(|[r, g, b]| Rgb(r, g, b))
}

#[cfg(test)]
mod plan_ugo_tests {
    use crate::{
        engine::Session,
        render::{self, Prim, Rgb},
    };
    use serde_json::json;

    #[test]
    fn plan_ugo_uses_fire_and_notification_profiles_with_a_line_override() {
        let mut s = Session::new();
        let r = s
            .script(
                r#"
            family {"name":"UGO","category":"equipment","types":{"A":{}},"symbols":[{"dot":{"centre":[0,0],"radius":150}}]}
            @red = component {"family":"UGO","at":[0,0]}
            @purple = component {"family":"UGO","at":[1000,0]}
            @green = component {"family":"UGO","at":[2000,0]}
            electrical_line {"source":"@red","devices":[],"profile":"sps"}
            electrical_line {"source":"@purple","devices":[],"profile":"soue_voice"}
            @line = electrical_line {"source":"@green","devices":[],"profile":"soue_sound"}
        "#,
            )
            .unwrap();
        let colors = |session: &Session| {
            let (level, _) = session.model.levels()[0];
            let drawing = render::plan(&session.model, level, 600, 400);
            std::array::from_fn::<_, 3, _>(|i| {
                let id = r[i + 1]["id"].as_u64().unwrap();
                drawing
                    .prims
                    .iter()
                    .zip(&drawing.owners)
                    .find_map(|(prim, owner)| match prim {
                        Prim::Fill { color, .. } if *owner == Some(id) => Some(*color),
                        _ => None,
                    })
                    .unwrap()
            })
        };
        assert_eq!(colors(&s), [Rgb(196, 25, 34), Rgb(130, 58, 126), Rgb(0, 119, 62)]);
        s.execute("electrical_line_edit", &json!({"id":r[6]["id"],"ugo_color":[10,20,30]})).unwrap();
        assert_eq!(colors(&s)[2], Rgb(10, 20, 30));
    }
}
