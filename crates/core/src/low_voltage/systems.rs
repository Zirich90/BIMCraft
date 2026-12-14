//! Design profiles for explicitly classified low-voltage lines.
use crate::{
    model::{Element, Id, Model},
    render::Rgb,
};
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
    Suppression,
    Lan,
    Intercom,
}

impl System {
    pub const ALL: [Self; 11] = [
        Self::Sps,
        Self::SoueLight,
        Self::SoueSound,
        Self::SoueVoice,
        Self::Sot,
        Self::Skud,
        Self::Ots,
        Self::Mgn,
        Self::Suppression,
        Self::Lan,
        Self::Intercom,
    ];
    pub const GRAPHIC_SYSTEMS: [Self; 12] = [
        Self::Sps,
        Self::SoueLight,
        Self::SoueSound,
        Self::SoueVoice,
        Self::Sot,
        Self::Skud,
        Self::Ots,
        Self::Mgn,
        Self::Sks,
        Self::Suppression,
        Self::Lan,
        Self::Intercom,
    ];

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
            Self::Suppression => "suppression",
            Self::Lan => "lan",
            Self::Intercom => "intercom",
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
            Self::Suppression => "AUP-",
            Self::Lan => "LAN-",
            Self::Intercom => "DS-",
            Self::Sks => "SKS-",
        }
    }

    pub const fn default_color(self) -> [u8; 3] {
        match self {
            Self::Sps => [196, 25, 34],
            Self::SoueVoice => [130, 58, 126],
            Self::SoueLight | Self::SoueSound => [0, 119, 62],
            Self::Ots => [25, 73, 166],
            Self::Skud => [160, 77, 0],
            Self::Sot => [64, 130, 109],
            Self::Mgn => [0, 77, 41],
            Self::Sks | Self::Lan => [0, 145, 149],
            Self::Suppression => [255, 113, 0],
            Self::Intercom => [81, 23, 80],
        }
    }

    pub fn color(self, model: &crate::model::Model) -> [u8; 3] {
        model.low_voltage_graphics.colors.get(&self).copied().unwrap_or_else(|| self.default_color())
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
            "suppression" | "пожаротушение" | "ауп" => Some(Self::Suppression),
            "lan" | "lvs" | "лвс" => Some(Self::Lan),
            "intercom" | "двусторонняя связь" | "двухсторонняя связь" => Some(Self::Intercom),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagramPaper {
    A4,
    #[default]
    A3,
}

impl DiagramPaper {
    pub const fn label(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
        }
    }

    pub const fn size(self) -> crate::geom::P2 {
        match self {
            Self::A4 => crate::geom::P2(210.0, 297.0),
            Self::A3 => crate::geom::P2(420.0, 297.0),
        }
    }
}

/// Bounded presentation settings shared by the live overview and the PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OverviewStyle {
    #[serde(deserialize_with = "overview_group_count")]
    pub groups_per_block: u8,
    pub inline_terminal: bool,
}

fn overview_group_count<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let count = u8::deserialize(d)?;
    if (1..=7).contains(&count) { Ok(count) } else { Err(serde::de::Error::custom("groups_per_block must be 1..7")) }
}

impl Default for OverviewStyle {
    fn default() -> Self {
        Self { groups_per_block: 7, inline_terminal: true }
    }
}

impl OverviewStyle {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomLabel {
    Hidden,
    Number,
    NumberArea,
    NumberName,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoomLabels {
    pub plan: RoomLabel,
    pub model_3d: RoomLabel,
    pub sheet: RoomLabel,
}

impl Default for RoomLabels {
    fn default() -> Self {
        Self { plan: RoomLabel::Full, model_3d: RoomLabel::Hidden, sheet: RoomLabel::Full }
    }
}

impl RoomLabels {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Graphics {
    #[serde(skip_serializing_if = "RoomLabels::is_default")]
    pub room_labels: RoomLabels,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spds: Option<bool>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub colors: std::collections::BTreeMap<System, [u8; 3]>,
    pub paper: DiagramPaper,
    #[serde(skip_serializing_if = "OverviewStyle::is_default")]
    pub overview: OverviewStyle,
}

impl Graphics {
    pub(crate) fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

pub(crate) const GRAPHICS: crate::engine::Command = crate::commands::edit(
    "low_voltage_graphics",
    "Low Voltage Graphics",
    &[],
    "{room_labels?:{plan,model_3d,sheet}, spds?:bool|null, paper?:a4|a3, overview?:{groups_per_block?:1..7,inline_terminal?:bool}, colors?:{system:[r,g,b]|null}} configure overview paper and project system colors. Null resets a color to its default.",
    graphics,
);

fn graphics(s: &mut crate::engine::Session, p: &serde_json::Value) -> crate::commands::R {
    use crate::commands::{bad, only};
    let c = "low_voltage_graphics";
    only(c, p, &["paper", "colors", "overview", "spds", "room_labels"])?;
    let mut graphics = s.model.low_voltage_graphics.clone();
    if let Some(labels) = p.get("room_labels") {
        if !labels.is_object() {
            return Err(bad(c, "room_labels must be an object"));
        }
        only(c, labels, &["plan", "model_3d", "sheet"])?;
        for (key, mode) in [
            ("plan", &mut graphics.room_labels.plan),
            ("model_3d", &mut graphics.room_labels.model_3d),
            ("sheet", &mut graphics.room_labels.sheet),
        ] {
            if let Some(value) = labels.get(key) {
                *mode = serde_json::from_value(value.clone()).map_err(|e| bad(c, e.to_string()))?;
            }
        }
    }
    if let Some(spds) = p.get("spds") {
        graphics.spds = serde_json::from_value(spds.clone()).map_err(|_| bad(c, "spds must be true, false or null"))?;
    }
    if let Some(paper) = p.get("paper") {
        graphics.paper = serde_json::from_value(paper.clone()).map_err(|_| bad(c, "paper must be a4 or a3"))?;
    }
    if let Some(style) = p.get("overview") {
        graphics.overview = serde_json::from_value(style.clone()).map_err(|e| bad(c, e.to_string()))?;
    }
    if let Some(colors) = p.get("colors") {
        let colors = colors
            .as_object()
            .filter(|items| items.len() <= System::GRAPHIC_SYSTEMS.len())
            .ok_or_else(|| bad(c, "colors must map system names to RGB values or null"))?;
        for (name, value) in colors {
            let system = System::named(name).ok_or_else(|| bad(c, format!("unknown system {name}")))?;
            if value.is_null() {
                graphics.colors.remove(&system);
            } else {
                let rgb = serde_json::from_value(value.clone()).map_err(|_| bad(c, "a color must contain three bytes"))?;
                graphics.colors.insert(system, rgb);
            }
        }
    }
    if graphics != s.model.low_voltage_graphics {
        s.model_mut().low_voltage_graphics = graphics.clone();
    }
    Ok(serde_json::json!(graphics))
}

pub(crate) fn run_color(m: &crate::model::Model, run: &crate::model::Run, inherited: Option<System>) -> Option<crate::render::Rgb> {
    let head = run.route.and_then(|guid| m.elements.get(guid)).and_then(crate::model::Element::run);
    let [r, g, b] = run.plan_color.or_else(|| head.and_then(|head| head.plan_color)).or_else(|| {
        System::named(&run.system).or_else(|| head.and_then(|head| System::named(&head.system))).or(inherited).map(|system| system.color(m))
    })?;
    Some(crate::render::Rgb(r, g, b))
}

pub(crate) fn wire_profiles(m: &crate::model::Model) -> std::collections::BTreeMap<crate::ids::Guid, System> {
    let mut profiles = std::collections::BTreeMap::new();
    for element in m.elements.values() {
        if let crate::model::Element::ElectricalLine(line) = element
            && let Some(profile) = line.system_profile()
        {
            for &wire in &line.segments {
                profiles.entry(wire).or_insert(profile);
            }
        }
    }
    profiles
}

pub(super) fn param(value: &serde_json::Value) -> Result<Option<System>, String> {
    serde_json::from_value(value.clone()).map_err(|_| {
        "profile must be sps, soue_light, soue_sound, soue_voice, sot, skud, ots, mgn, sks, lan, suppression, intercom or null".into()
    })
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

pub(super) fn matches_name(system: System, name: &str) -> bool {
    System::named(name).map_or_else(|| section_for_name(name) == system.section(), |other| other == system)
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
        let Some([r, g, b]) = line.ugo_color.or_else(|| profile.map(|system| system.color(m))) else { continue };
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

pub(crate) fn unassigned_ugo_color(m: &crate::model::Model, category: crate::family::Category) -> Option<crate::render::Rgb> {
    use crate::{family::Category, render::Rgb};
    let profile = match category {
        Category::AlarmPanel | Category::SmokeDetector | Category::HeatDetector | Category::CallPoint => System::Sps,
        Category::Speaker => System::SoueVoice,
        Category::Sounder | Category::ExitSign => System::SoueSound,
        Category::MotionDetector => System::Ots,
        Category::Camera => System::Sot,
        _ => return None,
    };
    let [r, g, b] = profile.color(m);
    Some(Rgb(r, g, b))
}

pub(crate) fn component_ugo_color(m: &Model, c: &crate::model::Component, assigned: Option<Rgb>) -> Option<Rgb> {
    c.systems
        .first()
        .map(|system| {
            let [r, g, b] = system.color(m);
            Rgb(r, g, b)
        })
        .or(assigned)
        .or_else(|| {
            let family = m.families.get(&c.family)?;
            unassigned_ugo_color(m, family.category)
        })
}

/// Colours of classified model objects for the interactive 3D view, using the same
/// device, segment and route priorities as plan symbols and cable lines.
pub fn engineering_colors(m: &Model) -> Vec<(Id, Rgb)> {
    let profiles = wire_profiles(m);
    let devices = plan_ugo_colors(m);
    m.elements
        .iter()
        .filter_map(|(&id, e)| {
            let color = match e {
                Element::Component(c) => component_ugo_color(m, c, devices.get(&m.guid(id)).copied()),
                Element::Wire(run)
                | Element::CableCarrier(run)
                | Element::Cable(run)
                | Element::CableTray(run)
                | Element::Conduit(run)
                | Element::Pipe(run)
                | Element::Duct(run) => {
                    let profile = profiles.get(&m.guid(id)).or_else(|| run.route.and_then(|head| profiles.get(&head)));
                    run_color(m, run, profile.copied())
                }
                _ => None,
            }?;
            Some((id, color))
        })
        .collect()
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
                        Prim::Fill { color, .. } if *owner == Some(id) && *color != crate::render::PAPER => Some(*color),
                        _ => None,
                    })
                    .unwrap()
            })
        };
        assert_eq!(colors(&s), [Rgb(196, 25, 34), Rgb(130, 58, 126), Rgb(0, 119, 62)]);
        s.execute("electrical_line_edit", &json!({"id":r[6]["id"],"ugo_color":[10,20,30]})).unwrap();
        assert_eq!(colors(&s)[2], Rgb(10, 20, 30));
        let inks = super::engineering_colors(&s.model);
        for (i, color) in colors(&s).into_iter().enumerate() {
            assert!(inks.contains(&(r[i + 1]["id"].as_u64().unwrap(), color)));
        }
    }

    #[test]
    fn engineering_colors_follow_the_project_and_leave_architecture_alone() {
        let mut s = Session::new();
        s.script(
            r#"
            wall {"points":[[0,0],[4000,0]]}
            wire {"points":[[0,500],[1000,500],[1000,1500]],"system":"ots"}
            low_voltage_graphics {"colors":{"ots":[20,50,160]}}
        "#,
        )
        .unwrap();
        let inks = super::engineering_colors(&s.model);
        assert_eq!(inks.len(), 2);
        assert!(inks.iter().all(|(_, ink)| *ink == Rgb(20, 50, 160)));
    }
}

#[cfg(test)]
mod appearance_tests {
    use crate::{
        engine::Session,
        render::{self, Prim, Rgb},
    };
    use serde_json::json;

    #[test]
    fn secondary_equipment_is_drawn_but_counts_only_in_its_primary_system() {
        let mut s = Session::new();
        let r = s
            .script(
                r#"
            family {"name":"Panel Symbol","category":"equipment","types":{"A":{}},"symbols":[{"dot":{"centre":[0,0],"radius":100}}]}
            @device = component {"family":"Panel Symbol","at":[1000,1000]}
            modify {"id":"@device","systems":["sps","ots"]}
            low_voltage_graphics {"paper":"a4","colors":{"ots":[20,50,160]}}
            modify {"id":100000,"graphics":{"low_voltage_system":"ots"}}
        "#,
            )
            .unwrap();
        let id = r[1]["id"].as_u64().unwrap();
        let drawing = render::plan(&s.model, 100000, 600, 400);
        assert!(
            drawing
                .owners
                .iter()
                .zip(&drawing.prims)
                .any(|(o, p)| *o == Some(id) && matches!(p, Prim::Fill { color: Rgb(20, 50, 160), .. }))
        );
        assert!(
            drawing.owners.iter().zip(&drawing.prims).any(|(o, p)| *o == Some(id) && matches!(p, Prim::Fill { color: render::PAPER, .. }))
        );
        let primary = s.execute("electrical_specification", &json!({"system":"sps"})).unwrap();
        let secondary = s.execute("electrical_specification", &json!({"system":"ots"})).unwrap();
        assert_eq!(primary["rows"].as_array().unwrap().len(), 1);
        assert!(secondary["rows"].as_array().unwrap().is_empty());
        let page = s.execute("electrical_line_diagram", &json!({"system":"ots"})).unwrap();
        assert_eq!(page["paper_mm"], json!([210.0, 297.0]));
        assert_eq!(page["pages"], 1);
        let reopened = crate::model::Model::from_json(&s.model.to_json().unwrap()).unwrap();
        assert_eq!(reopened.low_voltage_graphics, s.model.low_voltage_graphics);
    }
}
