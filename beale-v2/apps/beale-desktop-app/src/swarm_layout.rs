//! Parent-led hexagonal swarms. Names never reserve layout space.
use beale_contracts::swarm::execution::{Conversation, LineageAgent};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};
type Cell = (i32, i32);
type Cells = BTreeMap<String, Cell>;
type Topology = Vec<(String, Option<String>, String)>;
#[derive(Default)]
pub(crate) struct LayoutCache(RefCell<Cache>);
#[derive(Default)]
struct Cache {
    session: String,
    topology: Topology,
    order: Vec<String>,
    cells: Cells,
    hub: String,
    bounded: Option<(i32, Cells)>,
}
pub(crate) struct Node {
    pub agent: LineageAgent,
    pub center: [f32; 2],
    pub size: f32,
    pub direct_children: usize,
    pub hub: bool,
}
pub(crate) struct Layout {
    pub nodes: Vec<Node>,
    pub height: f32,
    pub zoom: f32,
}
impl Node {
    pub(crate) fn hit_size(&self) -> [f32; 2] {
        [self.size.max(16.0); 2]
    }
}
pub(crate) const MIN_ZOOM: f32 = 0.18;
pub(crate) const MAX_ZOOM: f32 = 1.8;
fn point((q, r): Cell) -> [f32; 2] {
    [q as f32 * 0.866_025_4, r as f32 + q as f32 / 2.0]
}
fn radius((q, r): Cell) -> i32 {
    q.abs().max(r.abs()).max((q + r).abs())
}
fn ring(radius: i32, limit: Option<i32>) -> Vec<Cell> {
    let mut cell: Cell = (0, -radius);
    let mut cells = Vec::new();
    for (dq, dr) in [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)] {
        for _ in 0..radius {
            if limit.is_none_or(|limit| cell.0.abs() <= limit) {
                cells.push(cell);
            }
            cell = (cell.0 + dq, cell.1 + dr);
        }
    }
    cells
}
fn place_layer(
    ids: &[&str],
    cells: &mut Cells,
    occupied: &mut BTreeSet<Cell>,
    limit: Option<i32>,
) -> i32 {
    let perimeter = if ids.len() == 6 && occupied.contains(&(0, -1)) {
        2
    } else {
        ((ids.len() as i32 + 5) / 6).max(1)
    };
    let slots = ring(perimeter, limit)
        .into_iter()
        .filter(|cell| !occupied.contains(cell))
        .collect::<Vec<_>>();
    if ids.len() <= 36 && slots.len() >= ids.len() {
        for (index, id) in ids.iter().enumerate() {
            let cell = slots[index * slots.len() / ids.len()];
            cells.insert((*id).into(), cell);
            occupied.insert(cell);
        }
        return perimeter;
    }
    let mut cursor = 0;
    let mut outer = 0;
    while cursor < ids.len() {
        outer += 1;
        let slots = ring(outer, limit)
            .into_iter()
            .filter(|cell| !occupied.contains(cell))
            .collect::<Vec<_>>();
        let take = slots.len().min(ids.len() - cursor);
        for index in 0..take {
            let cell = slots[index * slots.len() / take];
            cells.insert(ids[cursor].into(), cell);
            occupied.insert(cell);
            cursor += 1;
        }
    }
    outer
}
fn build(agents: &[LineageAgent], order: &[String], limit: Option<i32>) -> (Cells, String) {
    let by_id = agents
        .iter()
        .map(|agent| (agent.id.as_str(), agent))
        .collect::<BTreeMap<_, _>>();
    let main = agents
        .iter()
        .find(|agent| agent.role == "main" && agent.parent_agent_id.is_none());
    let hub = agents
        .iter()
        .find(|agent| {
            agent.role == "orchestrator"
                && main
                    .is_none_or(|main| agent.parent_agent_id.as_deref() == Some(main.id.as_str()))
        })
        .or_else(|| agents.iter().find(|agent| agent.role == "orchestrator"))
        .or(main)
        .or_else(|| agents.first());
    let Some(hub) = hub else {
        return (Cells::new(), String::new());
    };
    let mut cells = Cells::from([(hub.id.clone(), (0, 0))]);
    let mut occupied = BTreeSet::from([(0, 0)]);
    if let Some(main) = main.filter(|main| main.id != hub.id) {
        cells.insert(main.id.clone(), (0, -1));
        occupied.insert((0, -1));
    }
    let first = order
        .iter()
        .filter_map(|id| by_id.get(id.as_str()).copied())
        .filter(|agent| {
            !cells.contains_key(&agent.id)
                && (agent.parent_agent_id.as_deref() == Some(hub.id.as_str())
                    || agent
                        .parent_agent_id
                        .as_deref()
                        .is_none_or(|parent| !by_id.contains_key(parent))
                    || main.is_some_and(|main| {
                        agent.parent_agent_id.as_deref() == Some(main.id.as_str())
                    }))
        })
        .map(|agent| agent.id.as_str())
        .collect::<Vec<_>>();
    let outer = place_layer(&first, &mut cells, &mut occupied, limit);
    let mut pending = order
        .iter()
        .filter(|id| !cells.contains_key(*id))
        .map(String::as_str)
        .collect::<Vec<_>>();
    while !pending.is_empty() {
        let next = pending
            .iter()
            .position(|id| {
                by_id[id]
                    .parent_agent_id
                    .as_ref()
                    .is_some_and(|parent| cells.contains_key(parent))
            })
            .unwrap_or(0);
        let id = pending.remove(next);
        let parent = by_id[id]
            .parent_agent_id
            .as_ref()
            .and_then(|parent| cells.get(parent))
            .copied()
            .unwrap_or((0, 0));
        let p = point(parent);
        let norm = p[0].hypot(p[1]).max(1.0);
        let target = [p[0] + p[0] / norm, p[1] + p[1] / norm];
        let first_ring = (radius(parent) + 1).max(outer + 1).max(1);
        let mut start = first_ring;
        let chosen = loop {
            let mut best = None;
            for r in start..start + 3 {
                for cell in ring(r, limit) {
                    if occupied.contains(&cell) {
                        continue;
                    }
                    let c = point(cell);
                    if parent != (0, 0) && c[0] * p[0] + c[1] * p[1] < norm * norm + norm * 0.4 {
                        continue;
                    }
                    let rank = (c[0] - target[0]).powi(2) + (c[1] - target[1]).powi(2);
                    if best.as_ref().is_none_or(|(known, _)| rank < *known) {
                        best = Some((rank, cell));
                    }
                }
            }
            if let Some((_, cell)) = best {
                break cell;
            }
            // In a narrow viewport an outward branch may need the next free
            // vertical cell rather than an unavailable horizontal sector.
            if limit.is_some()
                && let Some(cell) = (start..start + 3)
                    .flat_map(|r| ring(r, limit))
                    .filter(|cell| !occupied.contains(cell))
                    .min_by_key(|cell| (cell.1 - parent.1).abs())
            {
                break cell;
            }
            start += 3;
        };
        cells.insert(id.into(), chosen);
        occupied.insert(chosen);
    }
    (cells, hub.id.clone())
}
fn fit(cells: &Cells, viewport: [f32; 2]) -> f32 {
    let extent = cells
        .values()
        .map(|cell| point(*cell))
        .fold([0.0_f32; 2], |mut extent, p| {
            extent[0] = extent[0].max(p[0].abs());
            extent[1] = extent[1].max(p[1].abs());
            extent
        });
    for zoom in [
        1.0, 0.9, 0.8, 0.75, 0.7, 0.65, 0.6, 0.55, 0.5, 0.45, 0.4, 0.35, 0.3, 0.275, 0.25, 0.225,
        0.2, MIN_ZOOM,
    ] {
        let pitch = (92.0_f32 * zoom).max(20.0);
        let padding = (64.0 * zoom).max(16.0) + 24.0;
        if extent[0] * pitch * 2.0 + padding <= viewport[0]
            && extent[1] * pitch * 2.0 + padding <= viewport[1]
        {
            return zoom;
        }
    }
    MIN_ZOOM
}
impl LayoutCache {
    pub(crate) fn layout(
        &self,
        session: &str,
        agents: &[LineageAgent],
        _conversations: &[Conversation],
        viewport: [f32; 2],
        manual_zoom: Option<f32>,
    ) -> Layout {
        let topology = agents
            .iter()
            .map(|agent| {
                (
                    agent.id.clone(),
                    agent.parent_agent_id.clone(),
                    agent.role.clone(),
                )
            })
            .collect::<Vec<_>>();
        let mut cache = self.0.borrow_mut();
        if cache.session != session {
            *cache = Cache {
                session: session.into(),
                ..Default::default()
            };
        }
        if cache.topology != topology {
            let ids = agents
                .iter()
                .map(|agent| agent.id.as_str())
                .collect::<BTreeSet<_>>();
            cache.order.retain(|id| ids.contains(id.as_str()));
            for agent in agents {
                if !cache.order.contains(&agent.id) {
                    cache.order.push(agent.id.clone());
                }
            }
            (cache.cells, cache.hub) = build(agents, &cache.order, None);
            cache.topology = topology;
            cache.bounded = None;
        }
        let zoom = manual_zoom
            .unwrap_or_else(|| fit(&cache.cells, viewport))
            .clamp(MIN_ZOOM, MAX_ZOOM);
        let pitch = (92.0 * zoom).max(20.0);
        let half = (64.0 * zoom).max(16.0) / 2.0;
        let limit =
            (((viewport[0] / 2.0 - half - 12.0).max(0.0)) / (pitch * 0.866_025_4)).floor() as i32;
        let cells = if cache.cells.values().any(|cell| cell.0.abs() > limit) {
            if cache.bounded.as_ref().is_none_or(|(old, _)| *old != limit) {
                cache.bounded = Some((limit, build(agents, &cache.order, Some(limit)).0));
            }
            &cache.bounded.as_ref().unwrap().1
        } else {
            &cache.cells
        };
        let y_min = cells
            .values()
            .map(|cell| point(*cell)[1] * pitch)
            .fold(0.0_f32, f32::min);
        let origin = [
            viewport[0] / 2.0,
            (viewport[1] / 2.0).max(-y_min + half + 12.0),
        ];
        let mut direct = BTreeMap::<&str, usize>::new();
        let known = agents
            .iter()
            .map(|agent| agent.id.as_str())
            .collect::<BTreeSet<_>>();
        for agent in agents {
            if let Some(parent) = agent.parent_agent_id.as_deref()
                && known.contains(parent)
            {
                *direct.entry(parent).or_default() += 1;
            }
        }
        let mut height = viewport[1];
        let nodes = agents
            .iter()
            .map(|agent| {
                let children = direct.get(agent.id.as_str()).copied().unwrap_or(0);
                let p = point(cells[&agent.id]);
                let center = [origin[0] + p[0] * pitch, origin[1] + p[1] * pitch];
                let size =
                    ((28.0 + 7.0 * (children as f32 + 1.0).log2()).min(64.0) * zoom).max(8.0);
                height = height.max(center[1] + size.max(16.0) / 2.0 + 12.0);
                Node {
                    agent: agent.clone(),
                    center,
                    size,
                    direct_children: children,
                    hub: agent.id == cache.hub,
                }
            })
            .collect();
        Layout {
            nodes,
            height,
            zoom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn agent(id: usize, parent: Option<usize>) -> LineageAgent {
        LineageAgent {
            id: format!("agent-example-{id}"),
            parent_agent_id: parent.map(|id| format!("agent-example-{id}")),
            role: if id == 0 {
                "main"
            } else if id == 1 {
                "orchestrator"
            } else {
                "worker"
            }
            .into(),
            status: "completed".into(),
        }
    }
    fn swarm(count: usize) -> Vec<LineageAgent> {
        (0..count)
            .map(|id| {
                agent(
                    id,
                    if id == 0 {
                        None
                    } else if id == 1 {
                        Some(0)
                    } else {
                        Some(1)
                    },
                )
            })
            .collect()
    }
    #[test]
    fn orchestrator_is_centered_main_is_above_and_size_counts_direct_children() {
        let mut agents = swarm(31);
        agents.push(agent(31, Some(4)));
        agents.push(agent(32, Some(31)));
        let layout =
            LayoutCache::default().layout("session-example", &agents, &[], [1250.0, 770.0], None);
        let node = |id| {
            layout
                .nodes
                .iter()
                .find(|node| node.agent.id == format!("agent-example-{id}"))
                .unwrap()
        };
        assert_eq!(node(1).center, [625.0, 385.0]);
        assert_eq!(node(0).center[0], node(1).center[0]);
        assert!(node(0).center[1] < node(1).center[1]);
        assert_eq!(node(0).direct_children, 1);
        assert_eq!(node(1).direct_children, 29);
        assert_eq!(node(4).direct_children, 1);
        assert_eq!(node(0).size, node(4).size);
        assert!(node(1).size > node(0).size);
        let distance = |id| {
            (node(id).center[0] - node(1).center[0]).hypot(node(id).center[1] - node(1).center[1])
        };
        assert!(distance(31) > (2..31).map(distance).fold(0.0_f32, f32::max));
        assert!(distance(32) > distance(31));
    }
    #[test]
    fn ordinary_children_surround_the_orchestrator_on_a_hexagonal_perimeter() {
        let agents = swarm(31);
        let order = agents
            .iter()
            .map(|agent| agent.id.clone())
            .collect::<Vec<_>>();
        let (cells, _) = build(&agents, &order, None);
        let children = (2..31)
            .map(|id| cells[&format!("agent-example-{id}")])
            .collect::<Vec<_>>();
        assert!(children.iter().all(|cell| radius(*cell) == 5));
        for sector in 0..6 {
            assert!(children.iter().any(|cell| {
                let p = point(*cell);
                let angle = (p[0].atan2(-p[1]) + std::f32::consts::TAU) % std::f32::consts::TAU;
                (angle / (std::f32::consts::PI / 3.0)) as usize == sector
            }));
        }
    }
    #[test]
    fn auto_fit_keeps_a_thousand_agents_inside_a_desktop_viewport() {
        let agents = swarm(1000);
        let viewport = [1328.0, 770.0];
        let layout = LayoutCache::default().layout("session-example", &agents, &[], viewport, None);
        assert!(layout.zoom < 0.3);
        assert_eq!(layout.height, viewport[1]);
        assert_eq!(layout.nodes.len(), 1000);
        for (i, a) in layout.nodes.iter().enumerate() {
            let h = a.hit_size();
            assert!(a.center[0] >= h[0] / 2.0 && a.center[0] + h[0] / 2.0 <= viewport[0]);
            assert!(a.center[1] >= h[1] / 2.0 && a.center[1] + h[1] / 2.0 <= viewport[1]);
            for b in &layout.nodes[i + 1..] {
                let k = b.hit_size();
                assert!(
                    (a.center[0] - b.center[0]).abs() >= (h[0] + k[0]) / 2.0
                        || (a.center[1] - b.center[1]).abs() >= (h[1] + k[1]) / 2.0
                );
            }
        }
    }
    #[test]
    fn compact_and_manual_views_keep_targets_separate_and_reflow_back() {
        let agents = swarm(300);
        let cache = LayoutCache::default();
        for width in [260.0, 500.0, 1200.0] {
            for zoom in [0.18, 0.6, 1.0, 1.6] {
                let layout =
                    cache.layout("session-example", &agents, &[], [width, 720.0], Some(zoom));
                for (i, a) in layout.nodes.iter().enumerate() {
                    let h = a.hit_size();
                    assert!(a.center[0] >= h[0] / 2.0 && a.center[0] + h[0] / 2.0 <= width);
                    for b in &layout.nodes[i + 1..] {
                        let k = b.hit_size();
                        assert!(
                            (a.center[0] - b.center[0]).abs() >= (h[0] + k[0]) / 2.0
                                || (a.center[1] - b.center[1]).abs() >= (h[1] + k[1]) / 2.0
                        );
                    }
                }
            }
        }
        let expanded = cache.layout("session-example", &agents, &[], [1250.0, 720.0], None);
        let fresh =
            LayoutCache::default().layout("session-example", &agents, &[], [1250.0, 720.0], None);
        for (a, b) in expanded.nodes.iter().zip(&fresh.nodes) {
            assert_eq!(a.center, b.center);
        }
    }
    #[test]
    fn cyclic_and_missing_parent_records_still_get_unique_positions() {
        let mut agents = swarm(5);
        agents[2].parent_agent_id = Some(agents[3].id.clone());
        agents[3].parent_agent_id = Some(agents[2].id.clone());
        agents[4].parent_agent_id = Some("missing-example".into());
        let layout =
            LayoutCache::default().layout("session-example", &agents, &[], [1200.0, 770.0], None);
        let unique = layout
            .nodes
            .iter()
            .map(|node| (node.center[0].to_bits(), node.center[1].to_bits()))
            .collect::<BTreeSet<_>>();
        assert_eq!(unique.len(), agents.len());
    }
}
