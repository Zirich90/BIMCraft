//! Display-only formatting. Procurement lengths remain in metres, independently of drawing units.
use crate::lang::{self, Lang, tf};
use bimcraft_i18n::msg;

pub(crate) fn number(value: Option<f64>, places: usize) -> String {
    let Some(value) = value else { return "—".into() };
    let text = format!("{value:.places$}");
    let text = if places == 0 { text.as_str() } else { text.trim_end_matches('0').trim_end_matches('.') };
    let small = value != 0. && (text == "0" || text == "-0");
    let text = if small {
        let limit = 10f64.powi(-(places as i32));
        if value > 0. { format!("<{limit:.places$}") } else { format!(">-{limit:.places$}") }
    } else {
        text.to_owned()
    };
    match lang::get() {
        Lang::English | Lang::Chinese | Lang::TraditionalChinese => text,
        _ => text.replace('.', ","),
    }
}

pub(crate) fn product_warning(item: &serde_json::Value) -> Option<String> {
    item["type_guid"].as_str()?;
    let name = item["name"].as_str()?;
    let position = item["position"].as_u64()?;
    let fields = missing_fields(item)?;
    let prompt = tf(msg!("{} · Complete the catalogue entry"), &[name]);
    Some(format!("№{position} · {prompt} · {fields}"))
}

pub(crate) fn missing_fields(item: &serde_json::Value) -> Option<String> {
    let fields = item["missing_product_fields"]
        .as_array()?
        .iter()
        .map(|field| match field.as_str()? {
            "description" => Some(lang::t(msg!("Description"))),
            "brand" => Some(lang::t(msg!("Brand"))),
            "article" => Some(lang::t(msg!("Article"))),
            "manufacturer" => Some(lang::t(msg!("Manufacturer"))),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    (!fields.is_empty()).then(|| fields.join(", "))
}

pub(crate) fn specification_warning(warning: &str) -> String {
    if let Some((name, fields)) = warning.rsplit_once(": missing product fields ")
        && fields.split(", ").all(|field| matches!(field, "description" | "brand" | "article" | "manufacturer"))
        && lang::get() != Lang::English
    {
        return tf(msg!("{} · Complete the catalogue entry"), &[name]);
    }
    if let Some(name) = warning.strip_suffix(" · Уточните данные изделия в каталоге") {
        return tf(msg!("{} · Complete the catalogue entry"), &[name]);
    }
    if let Some(id) = warning.strip_prefix("Element ").and_then(|s| s.strip_suffix(": placeholder type excluded from specification")) {
        return tf(msg!("Element {}: placeholder type excluded from specification"), &[id]);
    }
    if let Some(id) = warning.strip_suffix(" · Уточните исполнение и сертификат ОКЛ") {
        let location = id.strip_suffix(" · Без КНС").map(|number| format!("{number} · {}", lang::t(msg!("Without carrier"))));
        let id = location.as_deref().unwrap_or(id);
        return tf(msg!("{} · Confirm the fire-resistant cable system and its certificate"), &[id]);
    }
    warning.to_owned()
}
