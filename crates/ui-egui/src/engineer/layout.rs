//! User preferences only. Project IDs, filters and drafts never enter this profile.

use egui::{Rect, vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Navigator {
    Browser,
    Systems,
    Sheets,
    Scripts,
    Tools,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Layout {
    pub navigator: Option<Navigator>,
    pub browser_tab: crate::browser::Tab,
    pub pinned_parameters: bool,
    pub navigator_width: Option<u16>,
    pub parameters_width: Option<u16>,
    pub review_width: u8,
    pub review_height: u8,
    pub review_x: u8,
    pub review_y: u8,
    pub review_calculations: bool,
    pub bill_of_quantities: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            navigator: None,
            browser_tab: Default::default(),
            pinned_parameters: false,
            navigator_width: None,
            parameters_width: None,
            review_width: 100,
            review_height: 100,
            review_x: 0,
            review_y: 0,
            review_calculations: false,
            bill_of_quantities: false,
        }
    }
}

impl Layout {
    pub(crate) fn from_json(v: &Value, base: Self) -> Self {
        let percent = |name, fallback, min| v[name].as_u64().filter(|n| (min..=100).contains(n)).map_or(fallback, |n| n as u8);
        let flag = |name, fallback| v[name].as_bool().unwrap_or(fallback);
        Self {
            navigator: serde_json::from_value(v["navigator"].clone()).unwrap_or(base.navigator),
            browser_tab: serde_json::from_value::<crate::browser::Tab>(v["browser_tab"].clone())
                .ok()
                .filter(|tab| tab.ready())
                .unwrap_or(base.browser_tab),
            pinned_parameters: flag("pinned_parameters", base.pinned_parameters),
            parameters_width: v["parameters_width"]
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .filter(|n| Self::column_range(f32::INFINITY).contains(n)),
            navigator_width: v["navigator_width"].as_u64().filter(|n| (250..=460).contains(n)).map(|n| n as u16),
            review_width: percent("review_width", base.review_width, 65),
            review_height: percent("review_height", base.review_height, 60),
            review_x: percent("review_x", base.review_x, 0),
            review_y: percent("review_y", base.review_y, 0),
            review_calculations: flag("review_calculations", base.review_calculations),
            bill_of_quantities: flag("bill_of_quantities", base.bill_of_quantities),
        }
    }

    pub(crate) fn column_range(screen: f32) -> std::ops::RangeInclusive<u16> {
        240..=if screen < 1100. { 304 } else { 336 }
    }

    pub(crate) fn column_width(self, screen: f32) -> f32 {
        let range = Self::column_range(screen);
        let (min, max) = range.into_inner();
        f32::from(self.parameters_width.unwrap_or(min).clamp(min, max))
    }

    pub(crate) fn navigator_width(self, screen_width: f32) -> f32 {
        let width = self.navigator_width.map_or_else(|| if self.navigator == Some(Navigator::Systems) { 350. } else { 276. }, f32::from);
        width.min((screen_width * 0.44).max(180.))
    }

    pub(crate) fn review_rect(self, screen: Rect, paired: bool) -> (Rect, bool) {
        // The upper bar, navigator and (on a wide screen) tools keep their own space.
        let wide = screen.width() >= 1200.;
        let navigator = self.navigator_width(screen.width()).max(350.);
        let left = if screen.width() >= 780. { navigator + 26. } else { 8. };
        let top = if !wide && screen.height() >= 700. { 400. } else { 100. };
        let max_width = (screen.width() - left - if wide { 166. } else { 24. }).clamp(1., 1000.);
        let width = max_width * f32::from(self.review_width) / 100.;
        let columns = paired && wide && width >= 550.;
        let width = if columns { width } else { width.min(570.) };
        let max_height = (screen.height() - top - 65.).clamp(1., 610.);
        let height = max_height * f32::from(self.review_height) / 100.;
        let x = (max_width - width) * f32::from(self.review_x) / 100.;
        let y = (max_height - height) * f32::from(self.review_y) / 100.;
        (Rect::from_min_size(screen.min + vec2(left + x, top + y), vec2(width, height)), columns)
    }
}
