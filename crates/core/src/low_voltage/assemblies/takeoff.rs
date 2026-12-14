use super::*;
use crate::{
    low_voltage::quantity::{Bucket, Cause},
    model::MAX_POINTS,
};
#[derive(Default)]
struct Count {
    quantity: f64,
    ids: BTreeSet<Id>,
    marks: BTreeSet<String>,
}
#[derive(Default)]
pub(crate) struct Takeoff {
    rows: BTreeMap<(Bucket, String, usize), Count>,
    occurrences: usize,
}
impl Takeoff {
    pub(crate) fn add(
        &mut self,
        c: &Card,
        bucket: &Bucket,
        id: Option<Id>,
        mark: Option<&str>,
        length: f64,
        mounts: usize,
    ) -> Result<(), String> {
        self.occurrences += c.parts.len();
        if self.occurrences > 100_000 {
            return Err("Слишком много деталей сборок. Используйте фильтр системы.".into());
        }
        for (index, p) in c.parts.iter().enumerate() {
            let amount = p.amount(length, mounts);
            if amount == 0. {
                continue;
            }
            let count = self.rows.entry((bucket.clone(), c.key(), index)).or_default();
            count.quantity += amount;
            count.ids.extend(id);
            if let Some(mark) = mark {
                count.marks.insert(mark.into());
            }
        }
        Ok(())
    }
    pub(crate) fn append(
        self,
        m: &Model,
        table: &mut crate::schedule::Table,
        buckets: &mut Vec<Bucket>,
        items: &mut Vec<Value>,
        diagnostics: &mut Vec<(Cause, String)>,
    ) -> Result<(), String> {
        if self.rows.is_empty() {
            return Ok(());
        }
        if self.rows.len() + items.len() > MAX_POINTS {
            return Err("Слишком много строк спецификации.".into());
        }
        let mut products = BTreeMap::new();
        for (_, e) in m.library.entries() {
            if let Some(p) = &e.product
                && !p.article.is_empty()
            {
                products.entry((p.article.as_str(), p.manufacturer.as_str())).or_insert(p);
            }
        }
        for ((bucket, key, index), count) in self.rows {
            let card = &m.assemblies.cards[&key];
            let part = &card.parts[index];
            let linked = products.get(&(part.article.as_str(), part.manufacturer.as_str()));
            let brand = linked.map_or("", |p| p.brand.as_str());
            let mass = linked.and_then(|p| p.mass_kg);
            let ids: Vec<_> = count.ids.into_iter().collect();
            let guids: Vec<_> = ids.iter().map(|id| m.guid(*id)).collect();
            let quantity = (count.quantity * 1e9).round() / 1e9;
            if part.article.is_empty() || part.manufacturer.is_empty() {
                diagnostics.push((Cause::Position(items.len() + 1), format!("{key} · {} · уточните артикул и изготовителя", part.name)));
            }
            let position = items.len() + 1;
            items.push(json!({"position":position,"kind":"assembly","assembly":key,"name":part.name,"article":part.article,"manufacturer":part.manufacturer,"quantity":quantity,"unit":part.unit,"elements":ids,"guids":guids,"marks":count.marks,"rule":part.rule,"certificate":card.certificate,"minutes":card.minutes,"source":card.source}));
            table.rows.push(vec![
                json!(position),
                json!(part.name),
                json!(brand),
                json!(part.article),
                json!(part.manufacturer),
                json!(part.unit),
                json!(quantity),
                json!(mass),
                json!(key),
            ]);
            table.ids.push(ids);
            buckets.push(bucket);
        }
        Ok(())
    }
}
