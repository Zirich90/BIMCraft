use bimcraft_plugin_sdk::execute_as;
use serde_json::json;

/// Visit a bounded page at a time; only the caller's selected fields survive a page.
#[derive(serde::Deserialize)]
pub struct Element {
    pub id: u64,
    pub guid: String,
    pub mark_prefix: Option<String>,
    pub carrier: Option<String>,
    pub system: Option<String>,
    pub length: Option<f64>,
}

pub fn elements(category: &str, mut visit: impl FnMut(&Element) -> Result<(), String>) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    struct Page {
        count: usize,
        elements: Vec<Element>,
    }
    let mut offset = 0;
    loop {
        let page: Page = execute_as(
            "elements",
            &json!({"category":category,"fields":["id","guid","mark_prefix","carrier","system","length"],"offset":offset,"limit":64}),
        )?;
        for row in &page.elements {
            visit(row)?;
        }
        offset += page.elements.len();
        if page.elements.is_empty() || offset >= page.count {
            return Ok(());
        }
    }
}
