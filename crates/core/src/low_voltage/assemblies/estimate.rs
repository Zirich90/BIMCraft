use super::*;
impl Part {
    pub(super) fn amount(&self, length: f64, mounts: usize) -> f64 {
        let base = match self.rule.as_str() {
            "metre" => length,
            "mount" | "rail" | "console" => mounts as f64,
            _ => 1.,
        };
        let amount = base * self.quantity;
        if self.unit.trim_end_matches('.') == "шт" { amount.ceil() } else { amount }
    }
}
impl Card {
    pub(in crate::low_voltage) fn edge(&self) -> f64 {
        if self.target == "okl" && stock::built_in(self) { 50. } else { f64::INFINITY }
    }
    pub(super) fn estimate(&self, length: f64, mounts: usize, hourly: Option<f64>) -> Value {
        let mut materials = Some(0.);
        let mut minutes = Some(0.);
        let mut missing = Vec::new();
        for p in &self.parts {
            let n = p.amount(length, mounts);
            if n == 0. {
                continue;
            }
            materials = materials.zip(p.price_rub).map(|(sum, price)| sum + n * price);
            minutes = minutes.zip(p.labor_min).map(|(sum, time)| sum + n * time);
            if p.price_rub.is_none() || p.labor_min.is_none() {
                missing.push(&p.name);
            }
        }
        let money = |x: f64| (x * 100.).round() / 100.;
        let work = minutes.zip(hourly).map(|(time, rate)| money(time * rate / 60.));
        let parts = materials.map(money);
        let total = parts.zip(work).map(|(p, w)| money(p + w));
        json!({"name":self.name,"mounts":mounts,"materials_rub":parts,"labor_min":minutes,"labor_rub":work,"total_rub":total,"missing":missing})
    }
}

impl Card {
    pub(in crate::low_voltage) fn arm_mm(&self) -> Option<u16> {
        if self.support_kind() != Some("console") {
            return None;
        }
        match self.parts.first()?.article.as_str() {
            "PR08.2291" => Some(100),
            "PR08.2424" => Some(150),
            "PR08.2293" => Some(300),
            "CLP1CW-100-1" => Some(120),
            "CLP1CW-200-1" => Some(220),
            "BBL3010" => Some(137),
            "BBL3020" => Some(237),
            _ => None,
        }
    }
}
