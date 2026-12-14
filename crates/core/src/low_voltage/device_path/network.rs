//! Route over physical carrier axes. Projected cable landings are local to one axis and cannot create junctions.
use super::{COMMAND, Request, at, projection, xy};
use crate::{
    commands::bad,
    low_voltage::{
        carrier_edit::{near, on_axis},
        lines::system_key,
    },
    model::{Element, Id, Model, TOL},
    view3d::{P3, dot, sub},
};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap},
};

pub(super) struct Path {
    pub points: Vec<P3>,
    pub spans: Vec<(usize, Id)>,
}

struct Node {
    point: P3,
    edges: Vec<(usize, Id, u64)>,
    leads: [Option<Lead>; 2],
}
impl Node {
    fn new(point: P3) -> Self {
        Self { point, edges: vec![], leads: [None, None] }
    }
}
struct Lead {
    points: Vec<P3>,
    cost: u64,
}

fn distance(a: P3, b: P3) -> u64 {
    let d = sub(a, b);
    (dot(d, d).sqrt() * 1000.).round() as u64
}

impl Request<'_> {
    pub(super) fn network(&self, m: &Model, blocked: &BTreeSet<Id>) -> Result<Path, String> {
        let system = system_key(&self.system);
        let runs: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| {
                let Element::CableCarrier(host) = e else { return None };
                if blocked.contains(&id) || !host.compartments.is_empty() || (!host.system.is_empty() && system_key(&host.system) != system)
                {
                    return None;
                }
                Some((id, host, m.run_geom(e)?))
            })
            .collect();
        if runs.is_empty() {
            let reason = if m.elements.values().any(|e| matches!(e, Element::CableCarrier(_))) {
                "no compatible unpartitioned carrier"
            } else {
                "no carriers in the project"
            };
            return Err(bad(COMMAND, reason));
        }
        // Same end-on-axis rule and distance tolerance as the derived fittings.
        let mut ends: Vec<_> = runs.iter().filter(|(_, r, _)| r.join).flat_map(|(_, _, g)| [g.a, g.b]).collect();
        ends.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2])));
        let mut nodes: Vec<Node> = vec![];
        for p in ends {
            if !nodes.iter().rev().take_while(|n| p[0] - n.point[0] <= TOL).any(|n| near(n.point, p)) {
                nodes.push(Node::new(p));
            }
        }
        let joints = nodes.len();
        let grid = self.grid(m);
        let contacts = self.landings(m);
        for (id, host, g) in runs {
            let mut cuts = if host.join {
                let lo = nodes[..joints].partition_point(|n| n.point[0] < g.a[0].min(g.b[0]) - TOL);
                let hi = nodes[..joints].partition_point(|n| n.point[0] <= g.a[0].max(g.b[0]) + TOL);
                (lo..hi).filter(|&k| on_axis(nodes[k].point, &g)).collect::<Vec<_>>()
            } else {
                let first = nodes.len();
                nodes.extend([g.a, g.b].map(Node::new));
                vec![first, first + 1]
            };
            let axis = [xy(g.a), xy(g.b)];
            if (g.a[2] - g.b[2]).abs() <= TOL && axis[0].dist(axis[1]) > TOL {
                let along = (axis[1] - axis[0]).unit();
                for (side, contact) in contacts.iter().copied().enumerate() {
                    if self.ends[side].device.level != host.level {
                        continue;
                    }
                    let q = projection(axis, xy(contact));
                    let landing = at(q, g.a[2]);
                    let k = cuts.iter().copied().find(|&k| near(nodes[k].point, landing)).unwrap_or_else(|| {
                        let next = nodes.len();
                        nodes.push(Node::new(landing));
                        cuts.push(next);
                        next
                    });
                    let p = nodes[k].point;
                    let a = xy(contact);
                    let knee = a + along * (xy(p) - a).dot(along);
                    let mut points = vec![at(a, p[2]), at(knee, p[2]), p];
                    points.dedup_by(|a, b| near(*a, *b));
                    let Ok(points) = grid.detour(&points) else { continue };
                    let cost = distance(contact, points[0]) + points.windows(2).map(|w| distance(w[0], w[1])).sum::<u64>();
                    let lead = &mut nodes[k].leads[side];
                    if lead.as_ref().is_none_or(|old| old.cost > cost) {
                        *lead = Some(Lead { points, cost });
                    }
                }
            }
            let dir = sub(g.b, g.a);
            cuts.sort_by_key(|&k| (dot(sub(nodes[k].point, g.a), dir) / g.length() * 1000.).round() as i64);
            for pair in cuts.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let len = distance(nodes[a].point, nodes[b].point);
                if len <= (TOL * 1000.) as u64 {
                    continue;
                }
                nodes[a].edges.push((b, id, len));
                nodes[b].edges.push((a, id, len));
            }
        }
        shortest(&nodes, self.shortest).ok_or_else(|| bad(COMMAND, "no connected carrier path between the devices"))
    }
}

struct Step {
    node: usize,
    parent: Option<(usize, Id)>,
}

// Compare (uncovered, carried) or (total, uncovered), in micrometres. A second origin is needed
// when the best one at an exit is the exit itself (zero length inside a carrier).
fn shortest(nodes: &[Node], total: bool) -> Option<Path> {
    let mut queue = BinaryHeap::new();
    let mut reached = vec![Vec::new(); nodes.len()];
    let mut steps = vec![];
    for (i, n) in nodes.iter().enumerate() {
        if let Some(lead) = &n.leads[0] {
            queue.push(Reverse((lead.cost, if total { lead.cost } else { 0_u64 }, i, i, None)));
        }
    }
    let mut best = None;
    while let Some(Reverse((primary, secondary, i, origin, parent))) = queue.pop() {
        if reached[i].len() == 2 || reached[i].contains(&origin) {
            continue;
        }
        reached[i].push(origin);
        let step = steps.len();
        steps.push(Step { node: i, parent });
        if i != origin
            && let Some(end) = &nodes[i].leads[1]
        {
            let score = (primary + end.cost, if total { secondary + end.cost } else { secondary }, step);
            if best.is_none_or(|old| score < old) {
                best = Some(score);
            }
        }
        for &(next, id, len) in &nodes[i].edges {
            queue.push(Reverse((
                primary + if total { len } else { 0 },
                secondary + if total { 0 } else { len },
                next,
                origin,
                Some((step, id)),
            )));
        }
    }
    let (_, _, mut k) = best?;
    let exit = &nodes[steps[k].node].leads[1].as_ref()?.points;
    let mut trace = vec![];
    while let Some((prev, id)) = steps[k].parent {
        // Passing a branch on the same carrier does not split the physical cable.
        if trace.last().is_none_or(|&(last, _)| last != id) {
            trace.push((id, nodes[steps[k].node].point));
        }
        k = prev;
    }
    let mut points = nodes[steps[k].node].leads[0].as_ref()?.points.clone();
    let mut spans = vec![];
    for (id, p) in trace.into_iter().rev() {
        spans.push((points.len() - 1, id));
        points.push(p);
    }
    points.extend(exit.iter().rev().skip(1).copied());
    Some(Path { points, spans })
}
