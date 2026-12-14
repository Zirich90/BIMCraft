use super::super::{lines, passages};
use super::*;
use std::cmp::Reverse;

pub(crate) const STOCK: Command =
    edit("assembly_stock", "Load standard assemblies", &[], "{} Merge the bundled revisions into the project.", stock::load);
pub(crate) const SELECT: Command = other(
    "assembly_select",
    "Suggest assemblies",
    "{ids:[id]|passage:mark,minutes?:number,hourly_rub?:number,choice?:key} Preview compatible revisions.",
    |s, p| select(s, p, false),
);
pub(crate) const AUTO: Command = edit(
    "assembly_auto",
    "Assign suggested assemblies",
    &[],
    "{ids:[id]|passage:mark,minutes?:number,reviewed?:bool,hourly_rub?:number,choice?:key,expected?:array} Recheck and assign the best matches together.",
    |s, p| select(s, p, true),
);

pub fn priority(name: &str) -> usize {
    let name = name.to_lowercase();
    ["промрукав", "iek", "иэк", "dkc", "дкс"].iter().position(|k| name.contains(k)).unwrap_or(5)
}
fn rank(c: &Card) -> (Reverse<u8>, usize, &str, Reverse<u32>) {
    let specificity = u8::from(!c.host_type.is_empty()) + u8::from(!c.base.is_empty()) + u8::from(!c.cables.is_empty());
    (Reverse(specificity), c.parts.first().map_or(5, |p| priority(&p.manufacturer)), &c.code, Reverse(c.version))
}
struct Need<'a> {
    target: &'static str,
    minutes: u32,
    conflict: Option<String>,
    cables: BTreeSet<&'a str>,
}
struct Routes<'a> {
    sharing: lines::RingSharing,
    wires: BTreeMap<Guid, Vec<(Id, &'a crate::model::Run)>>,
    used: BTreeMap<Guid, f64>,
    envelopes: BTreeMap<Guid, [f64; 3]>,
}
impl<'a> Routes<'a> {
    fn new(m: &'a Model) -> Self {
        let mut wires: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (&id, e) in m.elements.iter() {
            if let Element::Wire(w) = e
                && let Some(g) = w.carrier
            {
                wires.entry(g).or_default().push((id, w));
            }
        }
        Self { sharing: lines::RingSharing::for_model(m), wires, used: m.carrier_sections(), envelopes: m.carrier_envelopes() }
    }
}
fn need<'a>(m: &'a Model, id: Id, routes: &Routes<'a>, minutes: u32) -> Result<Need<'a>, String> {
    let e = m.elements.get(id).ok_or("Объект не найден.")?;
    if let Some(key) = assigned(e) {
        return Err(format!("Уже назначено {key}. Сначала снимите назначение."));
    }
    if matches!(e,Element::Component(d) if d.is_placed()) {
        return Ok(Need { target: "device", minutes: 0, conflict: None, cables: BTreeSet::new() });
    }
    let Element::CableCarrier(_) = e else { return Err("Выберите КНС или прибор.".into()) };
    let guid = m.guid(id);
    let mut cables = BTreeSet::new();
    let mut conflict = None;
    let mut class = None;
    for &(i, w) in routes.wires.get(&guid).into_iter().flatten() {
        let protected = routes.sharing.protected(m, i).ok_or_else(|| format!("Укажите систему кабеля {i}."))?;
        let pair = (protected, routes.sharing.voice(m, i));
        if class.replace(pair).is_some_and(|prev| prev != pair) {
            return Err("Разделите линии с разными требованиями к ОКЛ или СОУЭ 100 В.".into());
        }
        if protected && conflict.is_none() {
            conflict = stock::check_wire(m, w).err();
        }
        cables.insert(w.cable.as_str());
    }
    if !lines::section_fits(
        m,
        guid,
        routes.used.get(&guid).copied().unwrap_or_default(),
        routes.envelopes.get(&guid).copied().unwrap_or_default(),
    ) {
        return Err("Проверьте заполнение и полезное сечение КНС.".into());
    }
    let fire = class.is_some_and(|v| v.0);
    if fire && minutes == 0 {
        return Err("Задайте требуемое время работы ОКЛ в минутах.".into());
    }
    if class.is_none() && minutes > 0 {
        return Err("Для ОКЛ нужен кабель в КНС.".into());
    }
    Ok(Need { target: if fire { "okl" } else { "carrier" }, minutes: if fire { minutes } else { 0 }, conflict, cables })
}
fn select(s: &mut Session, p: &Value, write: bool) -> R {
    let cmd = if write { "assembly_auto" } else { "assembly_select" };
    only(cmd, p, &["ids", "passage", "minutes", "reviewed", "expected", "hourly_rub", "choice"])?;
    let hourly =
        p.get("hourly_rub").map(|v| v.as_f64().filter(|n| (0.0..=1e9).contains(n)).ok_or("Укажите ставку в рублях за час.")).transpose()?;
    let choice = p.get("choice").map(|v| v.as_str().ok_or("Укажите версию решения.")).transpose()?;
    let reviewed = crate::commands::flag(cmd, p, "reviewed")?;
    let minutes = match p.get("minutes") {
        None => 0,
        Some(v) => v.as_u64().filter(|&v| v <= 1440).ok_or("Укажите от 0 до 1440 минут.")? as u32,
    };
    let m = &s.model;
    let mut cards: BTreeMap<_, _> = stock::cards().iter().collect();
    for (k, c) in &m.assemblies.cards {
        if cards.insert(k, c).is_some_and(|old| old != c) {
            return Err(format!("Конфликт версии {k} с типовой базой."));
        }
    }
    let passage = if let Some(mark) = p.get("passage") {
        if p.get("ids").is_some() {
            return Err("Выберите проходку или объекты.".into());
        }
        Some(m.passages.iter().find(|v| mark == &v.mark).ok_or("Нет проходки с этой маркой.")?)
    } else {
        None
    };
    let ids = if passage.is_some() { vec![None] } else { ids_param(cmd, m, p)?.into_iter().map(Some).collect() };
    if ids.is_empty() {
        return Err("Выберите КНС или прибор.".into());
    }
    let routes = Routes::new(m);
    let mut rows = Vec::new();
    let mut groups: BTreeMap<String, Vec<Id>> = BTreeMap::new();
    let mut review = false;
    let mut gt = false;
    let mut ready = true;
    for id in ids {
        let req = match (id, passage) {
            (Some(i), _) => need(m, i, &routes, minutes),
            (_, Some(v)) if v.assembly.is_some() => Err("Проходке уже назначена сборка.".into()),
            (_, Some(v)) => passages::required(m, v).map(|n| Need {
                target: "passage",
                minutes: minutes.max(n.into()),
                conflict: None,
                cables: BTreeSet::new(),
            }),
            _ => Err("Объект не найден.".into()),
        };
        let mut options = Vec::new();
        let mut estimates = BTreeMap::new();
        let mut supports = BTreeMap::new();
        let length = id.and_then(|i| m.elements.get(i)).and_then(|e| m.run_geom(e)).map_or(0., |g| g.length() / 1000.);
        let mut reason;
        match req {
            Err(e) => reason = e,
            Ok(n) => {
                let label = match n.target {
                    "okl" => "ОКЛ",
                    "passage" => "проходки",
                    "device" => "прибора",
                    _ => "КНС",
                };
                reason = format!("В каталоге нет решений для {label}.");
                let mut progress = 0;
                for &c in cards.values().filter(|c| c.target == n.target) {
                    let host = if let Some(v) = passage {
                        if stock::marking(c) { stock::check_label(m, v, n.minutes) } else { check_host(m, c, &v.shape, Some(v.host)) }
                    } else if let Some(e) = id.and_then(|i| m.elements.get(i)) {
                        compatible(m, c, e)
                    } else {
                        continue;
                    };
                    let (stage, why) = if let Err(err) = host {
                        (1, err)
                    } else if let Some(err) = &n.conflict
                        && stock::built_in(c)
                    {
                        (4, err.clone())
                    } else if c.minutes < n.minutes && !stock::marking(c) {
                        (2, format!("{} мин меньше требуемых {} мин.", c.minutes, n.minutes))
                    } else if !c.cables.is_empty() && (n.cables.is_empty() || n.cables.iter().any(|v| !c.cables.iter().any(|k| k == v))) {
                        (3, format!("Сверьте марки кабелей с {}.", c.key()))
                    } else {
                        let mounts = if let Some(i) = id
                            && c.mounts()
                        {
                            let key = (c.pitch_mm, c.edge().is_finite(), c.support_kind(), c.arm_mm());
                            match supports.entry(key).or_insert_with(|| super::super::hardware::preview_supports(m, i, c)) {
                                Ok(n) => *n,
                                Err(err) => {
                                    progress = 5;
                                    reason = err.clone();
                                    continue;
                                }
                            }
                        } else {
                            0
                        };
                        estimates.insert(c.key(), c.estimate(length, mounts, hourly));
                        options.push(c);
                        continue;
                    };
                    if stage > progress {
                        progress = stage;
                        reason = why
                    }
                }
                if !options.is_empty() {
                    reason = label.to_owned();
                    if n.minutes > 0 {
                        reason.push_str(&format!(" · {} мин", n.minutes));
                    }
                    if !n.cables.is_empty() {
                        reason.push_str(&format!(" · {}", n.cables.into_iter().collect::<Vec<_>>().join(", ")));
                    }
                }
            }
        }
        options.sort_by(|a, b| rank(a).cmp(&rank(b)));
        if let Some(key) = choice {
            let index = options.iter().position(|c| c.key() == key).ok_or("Выбранное решение несовместимо с объектом.")?;
            options.rotate_left(index);
        }
        if let Some(c) = options.first() {
            gt |= c.target == "okl" && stock::built_in(c);
            review |= stock::marking(c) || c.support_kind().is_some() || c.target == "okl" || c.target == "passage" && c.minutes > 0;
            groups.entry(c.key()).or_default().extend(id);
        } else {
            ready = false;
        }
        rows.push(json!({"id":id,"passage":p["passage"],"reason":reason,"choices":options.iter().map(|c|c.key()).collect::<Vec<_>>(),"best":options.first(),"estimates":estimates}));
    }
    let result = json!({"rows":rows,"ready":ready,"review":review,"notice":if gt{stock::REVIEW}else if review{"Сверьте документы и условия применения сборки."}else{""}});
    if write {
        if !ready {
            return Err("Не для всех объектов есть решение. Проверьте подбор.".into());
        }
        if p.get("expected").is_some_and(|v| v != &result["rows"]) {
            return Err("Данные изменились. Повторите подбор.".into());
        }
        if review && !reviewed {
            return Err("Подтвердите проверку условий применения сборки.".into());
        }
        for (key, ids) in groups {
            if let Some(c) = stock::cards().get(&key) {
                insert(&mut s.model_mut().assemblies.cards, c.clone())?;
            }
            let args = if ids.is_empty() { json!({"key":key,"passage":p["passage"]}) } else { json!({"key":key,"ids":ids}) };
            apply(s, &args)?;
        }
    }
    Ok(result)
}
