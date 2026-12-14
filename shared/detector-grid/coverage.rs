use crate::geom::*;
impl Region {
    pub(crate) fn cover_where(&self, reach: f64, clear: impl Fn(P2) -> bool) -> Vec<P2> {
        let Some((lo, hi)) = bounds(&self.outer) else { return Vec::new() };
        let step = reach * std::f64::consts::SQRT_2;
        let n = |span: f64| (span / step).ceil().max(1.0) as usize;
        let (nx, ny) = (n(hi.0 - lo.0), n(hi.1 - lo.1));
        let (dx, dy) = ((hi.0 - lo.0) / nx as f64, (hi.1 - lo.1) / ny as f64);
        let clear = |p: P2| self.contains(p) && clear(p);
        let mut out = Vec::new();
        for j in 0..ny {
            for i in 0..nx {
                let centre = P2(lo.0 + dx * (i as f64 + 0.5), lo.1 + dy * (j as f64 + 0.5));
                let found = if clear(centre) {
                    Some(centre)
                } else {
                    (0..=10)
                        .flat_map(|a| {
                            (0..=10).map(move |b| P2(centre.0 + dx * (a as f64 / 10.0 - 0.5), centre.1 + dy * (b as f64 / 10.0 - 0.5)))
                        })
                        .filter(|p| clear(*p))
                        .min_by(|a, b| a.dist(centre).total_cmp(&b.dist(centre)))
                };
                out.extend(found);
            }
        }
        out
    }

    /// Fill sampled gaps in the grid. A wall or an island between a detector and a sample blocks its reach.
    /// Sample the room's edges as well as its interior so that small niches are not skipped by the lattice.
    pub(crate) fn complete_visible_cover(
        &self,
        points: &mut Vec<P2>,
        reach: f64,
        rectangle_margin: Option<f64>,
        max_points: usize,
        clear: impl Fn(P2) -> bool,
        world: impl Fn(P2) -> P2,
    ) -> Result<(), String> {
        const MAX_SAMPLES: usize = 32_000;
        const WORK: usize = 24_000_000;
        const LIMIT: &str = "the room exceeds the coverage sampling limit; divide the area into smaller rooms";
        let Some((lo, hi)) = bounds(&self.outer) else { return Ok(()) };
        let size = hi - lo;
        let step = reach * std::f64::consts::SQRT_2;
        let cells = |span: f64| (span / step).ceil().max(1.0);
        let nx = cells(size.0);
        let ny = cells(size.1);
        let corners = corners(&self.outer);
        if self.holes.is_empty()
            && corners.len() == 4
            && corners.iter().all(|p| (p.0 == lo.0 || p.0 == hi.0) && (p.1 == lo.1 || p.1 == hi.1))
            && rectangle_margin.is_some_and(|margin| margin <= (size.0 / nx).min(size.1 / ny) / 2.0)
            && points.len() == (nx * ny) as usize
        {
            return Ok(());
        }
        let edges: Vec<_> = std::iter::once(&self.outer).chain(&self.holes).flat_map(|r| ring_edges(r)).collect();
        let spacing = (reach / 8.0).min(250.0);
        let count = |span: f64| (span / spacing).ceil().max(1.0) as usize;
        let (nx, ny) = (count(size.0), count(size.1));
        let interior = nx.saturating_mul(ny);
        let perimeter = edges.iter().fold(0usize, |n, (a, b)| n.saturating_add(count(a.dist(*b))));
        let slots = interior.saturating_add(perimeter);
        if slots > MAX_SAMPLES || slots.saturating_mul(edges.len()).saturating_mul(2) > WORK {
            return Err(LIMIT.into());
        }
        let remaining = std::cell::Cell::new(WORK - slots * edges.len() * 2);
        let mut witnesses = Vec::with_capacity(slots);
        let candidates = std::cell::OnceCell::new();
        for j in 0..ny {
            for i in 0..nx {
                let p = P2(lo.0 + size.0 * (i as f64 + 0.5) / nx as f64, lo.1 + size.1 * (j as f64 + 0.5) / ny as f64);
                if self.contains(p) {
                    witnesses.push(p);
                }
            }
        }
        let interior_end = witnesses.len();
        for &(a, b) in &edges {
            let n = count(a.dist(b));
            witnesses.extend((0..n).map(|i| a + (b - a) * (i as f64 / n as f64)));
        }

        let spend = |cost: usize| -> Result<(), String> {
            remaining.set(remaining.get().checked_sub(cost).ok_or(LIMIT)?);
            Ok(())
        };
        let convex = self.holes.is_empty()
            && ring_edges(&corners).zip(corners.iter().cycle().skip(2)).all(|((a, b), &c)| (b - a).cross(c - b) >= 0.0);
        let visible = |a: P2, b: P2, distance: f64| -> Result<bool, String> {
            spend(edges.len())?;
            // Only crossings strictly before the sample can block it. Avoid a nearest-hit search for each ray.
            let dir = b - a;
            Ok(convex
                || !edges.iter().any(|&(p, q)| {
                    let edge = q - p;
                    let den = dir.cross(edge);
                    if den.abs() < 1e-12 {
                        return false;
                    }
                    let t = (p - a).cross(edge) / den;
                    t > 1e-9 && t * distance < distance - 1e-6 && (-1e-9..=1.0 + 1e-9).contains(&((p - a).cross(dir) / den))
                }))
        };
        for &target in &witnesses {
            spend(points.len())?;
            let mut covered = false;
            for &at in points.iter() {
                let delta = at - target;
                let distance = delta.dot(delta).sqrt();
                if distance <= reach + 1e-6 && visible(at, target, distance)? {
                    covered = true;
                    break;
                }
            }
            if covered {
                continue;
            }
            // Most rooms are covered by the first pass. Only test mounting clearances for a gap.
            let candidates = candidates.get_or_init(|| witnesses[..interior_end].iter().copied().filter(|p| clear(*p)).collect::<Vec<_>>());
            spend(candidates.len())?;
            let mut best = None;
            let mut distance = reach + 1e-6;
            for &at in candidates {
                let delta = at - target;
                let d = delta.dot(delta).sqrt();
                if d < distance && visible(at, target, d)? {
                    best = Some(at);
                    distance = d;
                }
            }
            let Some(at) = best else {
                let target = world(target);
                return Err(format!(
                    "no visible detector position reaches ({:.0}, {:.0}) with the requested clearances",
                    target.0, target.1
                ));
            };
            if points.len() >= max_points {
                return Err(format!("visibility coverage needs more than {max_points} detector positions"));
            }
            points.push(at);
        }
        Ok(())
    }
}
