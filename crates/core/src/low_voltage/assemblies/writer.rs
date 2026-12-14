//! The first Writer table is the editable source of installation assemblies.
use super::super::catalogue;
use super::*;
use crate::commands::{flag, string};
use std::{io::Write, path::Path};
pub(super) const SHEET: &str = "Монтажные решения";
const HEADER: [&str; 9] = ["BIMCraft 12.17", "Название", "Артикул", "Изготовитель", "Ед.", "Норма", "Расчёт", "руб./ед.", "чел.-мин/ед."];
fn rows(cards: &BTreeMap<String, Card>) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = |cells: [&str; 9]| rows.push(cells.map(str::to_owned).to_vec());
    row(HEADER);
    for c in cards.values() {
        row(["Решение", &c.code, &c.version.to_string(), &c.name, &c.target, &c.host_type, &c.base, "", ""]);
        row(["Условия", &c.pitch_mm.to_string(), &c.minutes.to_string(), &c.certificate, &c.source, &c.cables.join(";"), "", "", ""]);
        for p in &c.parts {
            row([
                "Деталь",
                &p.name,
                &p.article,
                &p.manufacturer,
                &p.unit,
                &p.quantity.to_string(),
                &p.rule,
                &p.price_rub.map(|x| x.to_string()).unwrap_or_default(),
                &p.labor_min.map(|x| x.to_string()).unwrap_or_default(),
            ]);
        }
    }
    rows
}

pub(crate) fn write_to_workbook(bytes: Vec<u8>, model: &Model) -> Result<Vec<u8>, String> {
    if model.assemblies.cards.is_empty() {
        return Ok(bytes);
    }
    catalogue::replace_sheet(&bytes, Some(SHEET), &rows(&model.assemblies.cards))
}

pub(crate) fn merge_workbook(model: &mut Model, bytes: &[u8]) -> Result<(), String> {
    if let Some(rows) = catalogue::read_sheet(bytes, Some(SHEET))? {
        for card in decode(rows)?.into_values() {
            insert(&mut model.assemblies.cards, card)?;
        }
    }
    Ok(())
}

fn read(path: &Path) -> Result<BTreeMap<String, Card>, String> {
    let bytes = catalogue::read_workbook(path)?;
    decode(catalogue::read_sheet(&bytes, Some(SHEET))?.ok_or("Лист «Монтажные решения» отсутствует.")?)
}

fn decode(rows: Vec<Vec<String>>) -> Result<BTreeMap<String, Card>, String> {
    let mut rows = rows.into_iter();
    let header = rows.next().ok_or("Нет заголовка базы.")?;
    if header != HEADER {
        return Err("Неверные заголовки листа «Монтажные решения».".into());
    }
    let mut cards = BTreeMap::new();
    let mut current = None;
    let mut conditions = false;
    for (i, mut r) in rows.enumerate() {
        let invalid = || format!("Проверьте строку {} базы монтажных решений.", i + 2);
        if r.len() > header.len() {
            return Err(invalid());
        }
        r.resize(9, String::new());
        let rate = |n: usize| {
            if r[n].trim().is_empty() { Ok(None) } else { r[n].trim().replace(',', ".").parse::<f64>().map(Some).map_err(|_| invalid()) }
        };
        let int = |n: usize| r[n].parse::<u32>().map_err(|_| invalid());
        match r[0].as_str() {
            "Решение" => {
                if let Some(c) = current.take() {
                    insert(&mut cards, c)?;
                }
                let c = Card {
                    code: r[1].clone(),
                    version: int(2)?,
                    name: r[3].clone(),
                    target: r[4].clone(),
                    host_type: r[5].clone(),
                    base: r[6].clone(),
                    ..Card::default()
                };
                if cards.contains_key(&c.key()) {
                    return Err(invalid());
                }
                current = Some(c);
                conditions = false;
            }
            "Условия" if !conditions => {
                let c = current.as_mut().ok_or_else(invalid)?;
                c.pitch_mm = int(1)?;
                c.minutes = int(2)?;
                c.certificate = r[3].clone();
                c.source = r[4].clone();
                if !r[5].is_empty() {
                    c.cables = r[5].split(';').map(str::to_owned).collect();
                }
                conditions = true;
            }
            "Деталь" if conditions => {
                current.as_mut().ok_or_else(invalid)?.parts.push(Part {
                    name: r[1].clone(),
                    article: r[2].clone(),
                    manufacturer: r[3].clone(),
                    unit: r[4].clone(),
                    quantity: r[5].replace(',', ".").parse().map_err(|_| invalid())?,
                    rule: r[6].clone(),
                    price_rub: rate(7)?,
                    labor_min: rate(8)?,
                });
            }
            _ => return Err(invalid()),
        }
    }
    if let Some(c) = current {
        insert(&mut cards, c)?;
    }
    Ok(cards)
}
fn path(s: &Session, p: &Value, cmd: &str) -> Result<PathBuf, String> {
    let path = catalogue::workbook_path(Path::new(&string(cmd, p, "path")?.ok_or("Выберите файл .ods")?))?;
    if s.path.as_deref().is_some_and(|own| super::super::odt::same_file(own, &path)) {
        return Err("База должна отличаться от файла проекта.".into());
    }
    Ok(path)
}
pub(super) fn inspect(s: &mut Session, p: &Value) -> R {
    only("assembly_inspect", p, &["path"])?;
    let path = path(s, p, "assembly_inspect")?;
    let cards = read(&path)?;
    Ok(json!({"path":path,"cards":cards}))
}
fn subset(cards: &mut BTreeMap<String, Card>, p: &Value) -> Result<bool, String> {
    let Some(value) = p.get("keys") else { return Ok(false) };
    let keys = value.as_array().filter(|v| !v.is_empty() && v.len() <= 512).ok_or("Выберите от 1 до 512 версий.")?;
    let mut selected = BTreeSet::new();
    for key in keys {
        let k = key.as_str().ok_or("Укажите код и версию.")?;
        if !cards.contains_key(k) || !selected.insert(k) {
            return Err(format!("Нет версии или повтор {k}."));
        }
    }
    cards.retain(|k, _| selected.contains(k.as_str()));
    Ok(true)
}
pub(super) fn import(s: &mut Session, p: &Value) -> R {
    only("assembly_import", p, &["path", "keys", "expected"])?;
    let path = path(s, p, "assembly_import")?;
    let mut incoming = read(&path)?;
    let partial = subset(&mut incoming, p)?;
    if let Some(expected) = p.get("expected")
        && expected != &json!(incoming)
    {
        return Err("Выбранные карточки изменились. Откройте файл повторно.".into());
    }
    let book = &mut s.model_mut().assemblies;
    let before = book.cards.len();
    for card in incoming.into_values() {
        insert(&mut book.cards, card)?;
    }
    if !partial {
        book.path = Some(path.clone());
    }
    Ok(json!({"path":path,"added":book.cards.len()-before,"total":book.cards.len()}))
}
pub(super) fn export(s: &mut Session, p: &Value) -> R {
    let cmd = "assembly_export";
    only(cmd, p, &["path", "update", "keys"])?;
    let path = path(s, p, cmd)?;
    let update = flag(cmd, p, "update")?;
    let book = &s.model.assemblies;
    let mut cards = book.cards.clone();
    let partial = subset(&mut cards, p)?;
    if partial && update {
        return Err("Выборку можно сохранить только в новый файл.".into());
    }
    let rows = rows(&cards);
    let mut backup = None;
    if update {
        if book.path.as_ref() != Some(&path) {
            return Err("Сначала подключите эту базу.".into());
        }
        let old = catalogue::read_workbook(&path)?;
        let existing = decode(catalogue::read_sheet(&old, Some(SHEET))?.ok_or("Лист «Монтажные решения» отсутствует.")?)?;
        if existing.iter().any(|(k, v)| book.cards.get(k) != Some(v)) {
            return Err("Внешние изменения. Загрузите файл и проверьте версии.".into());
        }
        if existing != book.cards {
            let mut copy = tempfile::Builder::new()
                .prefix("bimcraft-assembly-backup-")
                .suffix(".ods")
                .tempfile_in(path.parent().ok_or("Нет папки базы.")?)
                .map_err(|e| e.to_string())?;
            copy.write_all(&old).map_err(|e| e.to_string())?;
            if catalogue::read_workbook(&path)? != old {
                return Err("База изменилась во время записи.".into());
            }
            backup = Some(copy.keep().map_err(|e| e.to_string())?.1);
            crate::autosave::atomic_write_bytes(&path, &catalogue::replace_sheet(&old, Some(SHEET), &rows)?)?;
        }
    } else {
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Нет папки базы.")?).map_err(|e| e.to_string())?;
        temp.write_all(&catalogue::write_sheets([(SHEET, rows.as_slice())])?).map_err(|e| e.to_string())?;
        temp.persist_noclobber(&path).map_err(|e| format!("Выберите новое имя базы. {e}"))?;
    }
    let count = cards.len();
    if !partial {
        s.model_mut().assemblies.path = Some(path.clone());
    }
    Ok(json!({"path":path,"total":count,"backup":backup}))
}
