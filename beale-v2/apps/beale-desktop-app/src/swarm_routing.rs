//! Straight spokes and smooth, obstacle-avoiding conversation curves.
use crate::swarm_layout::Node;
use beale_contracts::swarm::execution::Conversation;
use std::{
    cell::RefCell,
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, HashMap, VecDeque},
    rc::Rc,
};
#[derive(Clone)]
pub(crate) struct Route {
    pub pair: [String; 2],
    pub points: Vec<[f32; 2]>,
}
#[derive(Default)]
pub(crate) struct RouteCache(RefCell<Cache>);
#[derive(Default)]
struct Cache {
    geometry: Vec<(String, [u32; 3])>,
    pairs: Vec<[String; 2]>,
    size: [u32; 2],
    routes: Rc<[Route]>,
}
#[derive(Clone, Copy)]
struct Rect {
    min: [f32; 2],
    max: [f32; 2],
}
#[cfg(test)]
fn obstacles(nodes: &[Node], padding: f32) -> Vec<Rect> {
    nodes
        .iter()
        .map(|node| {
            let half = node.size / 2.0 + padding;
            Rect {
                min: [node.center[0] - half, node.center[1] - half],
                max: [node.center[0] + half, node.center[1] + half],
            }
        })
        .collect()
}

struct Grid {
    step: f32,
    padding: f32,
    columns: usize,
    rows: usize,
    blocked: Vec<bool>,
    owners: Vec<usize>,
}
impl Grid {
    fn new(nodes: &[Node], width: f32, height: f32) -> Self {
        let step = 2.0;
        let padding = 2.0;
        let columns = (width / step).floor().max(1.0) as usize + 1;
        let rows = (height / step).floor().max(1.0) as usize + 1;
        let mut grid = Self {
            step,
            padding,
            columns,
            rows,
            blocked: vec![false; columns * rows],
            owners: vec![usize::MAX; columns * rows],
        };
        for (index, rect) in nodes.iter().enumerate().map(|(index, node)| {
            let [x, y] = node.center;
            let [hit_width, hit_height] = [node.size; 2];
            let top = hit_height / 2.0;
            (
                index,
                Rect {
                    min: [x - hit_width / 2.0 - padding, y - top - padding],
                    max: [
                        x + hit_width / 2.0 + padding,
                        y - top + hit_height + padding,
                    ],
                },
            )
        }) {
            let left = (rect.min[0] / step).ceil().max(0.0) as usize;
            let top = (rect.min[1] / step).ceil().max(0.0) as usize;
            let right = ((rect.max[0] / step).floor().max(0.0) as usize).min(columns - 1);
            let bottom = ((rect.max[1] / step).floor().max(0.0) as usize).min(rows - 1);
            for y in top..=bottom {
                for x in left..=right {
                    let cell = y * columns + x;
                    if !grid.blocked[cell] {
                        grid.owners[cell] = index;
                    } else if grid.owners[cell] != index {
                        grid.owners[cell] = usize::MAX - 1;
                    }
                    grid.blocked[cell] = true;
                }
            }
        }
        grid
    }
    fn point(&self, key: usize) -> [f32; 2] {
        [
            (key % self.columns) as f32 * self.step,
            (key / self.columns) as f32 * self.step,
        ]
    }
    fn cell(&self, point: [f32; 2]) -> usize {
        let x = ((point[0] / self.step).round().max(0.0) as usize).min(self.columns - 1);
        let y = ((point[1] / self.step).round().max(0.0) as usize).min(self.rows - 1);
        y * self.columns + x
    }
    fn port(&self, node: &Node, toward: [f32; 2]) -> Option<(usize, [f32; 2])> {
        let [x, y] = node.center;
        let half = node.size / 2.0;
        let [hit_width, hit_height] = [node.size; 2];
        let span = hit_width / 2.0;
        let gap = self.padding + self.step + 2.0;
        let top = hit_height / 2.0;
        [
            ([-1.0, 0.0], [x - span - gap, y]),
            ([1.0, 0.0], [x + span + gap, y]),
            ([0.0, -1.0], [x, y - top - gap]),
        ]
        .into_iter()
        .filter_map(|(direction, point)| {
            let key = self.cell(point);
            (!self.blocked[key]).then_some((
                key,
                [
                    x + direction[0] * (half + self.padding.min(5.0)),
                    y + direction[1] * (half + self.padding.min(5.0)),
                ],
            ))
        })
        .min_by(|(a, _), (b, _)| {
            let a = self.point(*a);
            let b = self.point(*b);
            ((a[0] - toward[0]).abs() + (a[1] - toward[1]).abs())
                .total_cmp(&((b[0] - toward[0]).abs() + (b[1] - toward[1]).abs()))
        })
    }
    // Many routes from a coordinator share one breadth-first tree per port,
    // rather than performing a separate graph search for every worker.
    fn tree(&self, start: usize) -> Vec<usize> {
        let mut parents = vec![usize::MAX; self.blocked.len()];
        parents[start] = start;
        let mut queue = VecDeque::from([start]);
        while let Some(cell) = queue.pop_front() {
            let (x, y) = (cell % self.columns, cell / self.columns);
            for (dx, dy) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx < 0 || ny < 0 || nx >= self.columns as isize || ny >= self.rows as isize {
                    continue;
                }
                let next = ny as usize * self.columns + nx as usize;
                if !self.blocked[next] && parents[next] == usize::MAX {
                    parents[next] = cell;
                    queue.push_back(next);
                }
            }
        }
        parents
    }
    fn tree_path(parents: &[usize], goal: usize) -> Option<Vec<usize>> {
        if parents[goal] == usize::MAX {
            return None;
        }
        let mut path = vec![goal];
        let mut cell = goal;
        while parents[cell] != cell {
            cell = parents[cell];
            path.push(cell);
        }
        path.reverse();
        Some(path)
    }
    fn search(&self, start: usize, goal: usize, margin: usize) -> Option<Vec<usize>> {
        let sx = start % self.columns;
        let sy = start / self.columns;
        let gx = goal % self.columns;
        let gy = goal / self.columns;
        let left = sx.min(gx).saturating_sub(margin);
        let right = (sx.max(gx) + margin).min(self.columns - 1);
        let top = sy.min(gy).saturating_sub(margin);
        let bottom = (sy.max(gy) + margin).min(self.rows - 1);
        let heuristic = |cell: usize| {
            ((cell % self.columns).abs_diff(gx) + (cell / self.columns).abs_diff(gy)) as u32 * 10
        };
        let mut heap = BinaryHeap::new();
        let mut costs = HashMap::new();
        let mut previous = HashMap::new();
        for direction in 0..4 {
            let state = start * 4 + direction;
            costs.insert(state, 0_u32);
            heap.push(Reverse((heuristic(start), 0_u32, state)));
        }
        let mut visits = 0;
        while let Some(Reverse((_, cost, state))) = heap.pop() {
            if costs.get(&state).copied() != Some(cost) {
                continue;
            }
            let cell = state / 4;
            if cell == goal {
                let mut path = vec![cell];
                let mut cursor = state;
                while let Some(&parent) = previous.get(&cursor) {
                    cursor = parent;
                    path.push(cursor / 4);
                }
                path.reverse();
                path.dedup();
                return Some(path);
            }
            visits += 1;
            if visits > 120_000 {
                break;
            }
            let x = cell % self.columns;
            let y = cell / self.columns;
            for (direction, dx, dy) in [(0, -1_isize, 0_isize), (1, 1, 0), (2, 0, -1), (3, 0, 1)] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx < left as isize
                    || nx > right as isize
                    || ny < top as isize
                    || ny > bottom as isize
                {
                    continue;
                }
                let next = ny as usize * self.columns + nx as usize;
                if self.blocked[next] {
                    continue;
                }
                let next_state = next * 4 + direction;
                let next_cost = cost + 10 + if direction == state % 4 { 0 } else { 5 };
                if costs
                    .get(&next_state)
                    .is_none_or(|known| next_cost < *known)
                {
                    costs.insert(next_state, next_cost);
                    previous.insert(next_state, state);
                    heap.push(Reverse((
                        next_cost + heuristic(next),
                        next_cost,
                        next_state,
                    )));
                }
            }
        }
        None
    }
}

fn simplify(points: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let mut result = Vec::<[f32; 2]>::new();
    for point in points {
        while result.len() > 1 {
            let a = result[result.len() - 2];
            let b = result[result.len() - 1];
            if ((b[0] - a[0]) * (point[1] - b[1]) - (b[1] - a[1]) * (point[0] - b[0])).abs() > 0.1 {
                break;
            }
            result.pop();
        }
        if result.last() != Some(&point) {
            result.push(point);
        }
    }
    result
}

fn crosses(a: [f32; 2], b: [f32; 2], rect: Rect) -> bool {
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for axis in 0..2 {
        let delta = b[axis] - a[axis];
        if delta.abs() < 0.001 {
            if a[axis] <= rect.min[axis] || a[axis] >= rect.max[axis] {
                return false;
            }
        } else {
            let first = (rect.min[axis] - a[axis]) / delta;
            let last = (rect.max[axis] - a[axis]) / delta;
            low = low.max(first.min(last));
            high = high.min(first.max(last));
        }
    }
    low < high && high > 0.0 && low < 1.0
}
struct Visibility<'a> {
    nodes: &'a [Node],
    grid: &'a Grid,
    size: [f32; 2],
    indices: BTreeMap<&'a str, usize>,
}
impl<'a> Visibility<'a> {
    fn new(nodes: &'a [Node], grid: &'a Grid, size: [f32; 2]) -> Self {
        Self {
            nodes,
            grid,
            size,
            indices: nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.agent.id.as_str(), index))
                .collect(),
        }
    }
    fn clear(&self, a: [f32; 2], b: [f32; 2], owners: [&str; 2]) -> bool {
        if [a, b]
            .iter()
            .any(|p| p[0] < 0.0 || p[1] < 0.0 || p[0] > self.size[0] || p[1] > self.size[1])
        {
            return false;
        }
        let indices = owners.map(|id| self.indices[id]);
        // Endpoints may cross their own pointer padding, but never their symbol.
        for index in indices {
            let node = &self.nodes[index];
            let half = node.size / 2.0 + 0.5;
            if crosses(
                a,
                b,
                Rect {
                    min: [node.center[0] - half, node.center[1] - half],
                    max: [node.center[0] + half, node.center[1] + half],
                },
            ) {
                return false;
            }
        }
        let steps =
            (((b[0] - a[0]).abs().max((b[1] - a[1]).abs()) / (self.grid.step * 0.35)).ceil()
                as usize)
                .max(1);
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let cell = self
                .grid
                .cell([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            if self.grid.blocked[cell] && !indices.contains(&self.grid.owners[cell]) {
                return false;
            }
        }
        true
    }
    fn clear_path(&self, points: &[[f32; 2]], owners: [&str; 2]) -> bool {
        points.windows(2).all(|p| self.clear(p[0], p[1], owners))
    }
    fn spoke(&self, a: &Node, b: &Node) -> Option<Vec<[f32; 2]>> {
        let owners = [a.agent.id.as_str(), b.agent.id.as_str()];
        let direct = vec![anchor(a, b.center), anchor(b, a.center)];
        if self.clear_path(&direct, owners) {
            return Some(direct);
        }
        if self.nodes.len() > 100 {
            return None;
        }
        let delta = [b.center[0] - a.center[0], b.center[1] - a.center[1]];
        let distance = delta[0].hypot(delta[1]).max(1.0);
        for amount in [0.12, -0.12, 0.25, -0.25, 0.45, -0.45, 0.7, -0.7] {
            let control = [
                (a.center[0] + b.center[0]) / 2.0 - delta[1] * amount,
                (a.center[1] + b.center[1]) / 2.0 + delta[0] * amount,
            ];
            let start = anchor(a, control);
            let end = anchor(b, control);
            let curve = quadratic(
                start,
                control,
                end,
                (distance / 8.0).ceil().clamp(16.0, 96.0) as usize,
            );
            if self.clear_path(&curve, owners) {
                return Some(curve);
            }
        }
        None
    }
    fn pull(&self, points: Vec<[f32; 2]>, owners: [&str; 2]) -> Vec<[f32; 2]> {
        let mut result = vec![points[0]];
        let mut cursor = 0;
        while cursor + 1 < points.len() {
            let mut low = cursor + 1;
            let mut high = points.len() - 1;
            while low < high {
                let next = (low + high).div_ceil(2);
                if self.clear(points[cursor], points[next], owners) {
                    low = next;
                } else {
                    high = next - 1;
                }
            }
            result.push(points[low]);
            cursor = low;
        }
        simplify(result)
    }
    fn smooth(&self, points: &[[f32; 2]], owners: [&str; 2]) -> Vec<[f32; 2]> {
        if points.len() < 3 {
            return points.to_vec();
        }
        let mut result = vec![points[0]];
        for index in 1..points.len() - 1 {
            let (a, b, c) = (points[index - 1], points[index], points[index + 1]);
            let before = (a[0] - b[0]).hypot(a[1] - b[1]);
            let after = (c[0] - b[0]).hypot(c[1] - b[1]);
            let mut radius = 64.0_f32.min(before * 0.45).min(after * 0.45);
            loop {
                let enter = [
                    b[0] + (a[0] - b[0]) * radius / before,
                    b[1] + (a[1] - b[1]) * radius / before,
                ];
                let leave = [
                    b[0] + (c[0] - b[0]) * radius / after,
                    b[1] + (c[1] - b[1]) * radius / after,
                ];
                let curve = quadratic(enter, b, leave, 12);
                if self.clear_path(&curve, owners) || radius < 0.05 {
                    result.extend(curve);
                    break;
                }
                radius *= 0.5;
            }
        }
        result.push(*points.last().unwrap());
        result
    }
}
fn anchor(node: &Node, toward: [f32; 2]) -> [f32; 2] {
    let delta = [toward[0] - node.center[0], toward[1] - node.center[1]];
    let length = delta[0].abs().max(delta[1].abs()).max(0.001);
    let radius = node.hit_size()[0] / 2.0 + 1.0;
    [
        node.center[0] + delta[0] * radius / length,
        node.center[1] + delta[1] * radius / length,
    ]
}
fn quadratic(a: [f32; 2], b: [f32; 2], c: [f32; 2], steps: usize) -> Vec<[f32; 2]> {
    (0..=steps)
        .map(|step| {
            let t = step as f32 / steps as f32;
            let u = 1.0 - t;
            [
                u * u * a[0] + 2.0 * u * t * b[0] + t * t * c[0],
                u * u * a[1] + 2.0 * u * t * b[1] + t * t * c[1],
            ]
        })
        .collect()
}
impl RouteCache {
    pub(crate) fn routes(
        &self,
        nodes: &[Node],
        conversations: &[Conversation],
        width: f32,
        height: f32,
    ) -> Rc<[Route]> {
        let geometry = nodes
            .iter()
            .map(|node| {
                (
                    node.agent.id.clone(),
                    [
                        node.center[0].to_bits(),
                        node.center[1].to_bits(),
                        node.size.to_bits(),
                    ],
                )
            })
            .collect::<Vec<_>>();
        let mut pairs = conversations
            .iter()
            .map(|c| [c.agent_a.clone(), c.agent_b.clone()])
            .collect::<Vec<_>>();
        pairs.sort();
        pairs.dedup();
        let size = [width.to_bits(), height.to_bits()];
        let mut cache = self.0.borrow_mut();
        if cache.geometry == geometry && cache.pairs == pairs && cache.size == size {
            return cache.routes.clone();
        }
        let mut routes = Vec::new();
        if !pairs.is_empty() {
            let grid = Grid::new(nodes, width, height);
            let visibility = Visibility::new(nodes, &grid, [width, height]);
            let by_id = nodes
                .iter()
                .map(|node| (node.agent.id.as_str(), node))
                .collect::<BTreeMap<_, _>>();
            let mut degree = BTreeMap::<&str, usize>::new();
            for pair in &pairs {
                for id in pair {
                    *degree.entry(id).or_default() += 1;
                }
            }
            let mut trees = HashMap::<usize, Vec<usize>>::new();
            for pair in &pairs {
                let Some((mut a, mut b)) =
                    by_id.get(pair[0].as_str()).zip(by_id.get(pair[1].as_str()))
                else {
                    continue;
                };
                if degree[b.agent.id.as_str()] > degree[a.agent.id.as_str()] {
                    std::mem::swap(&mut a, &mut b);
                }
                if let Some(points) = visibility.spoke(a, b) {
                    routes.push(Route {
                        pair: pair.clone(),
                        points,
                    });
                    continue;
                }
                let Some((start, anchor_a)) = grid.port(a, b.center) else {
                    continue;
                };
                let Some((goal, anchor_b)) = grid.port(b, a.center) else {
                    continue;
                };
                let path = if pairs.len() > 32 && degree[a.agent.id.as_str()] >= 8 {
                    Grid::tree_path(trees.entry(start).or_insert_with(|| grid.tree(start)), goal)
                } else {
                    grid.search(start, goal, 12)
                        .or_else(|| grid.search(start, goal, grid.columns.max(grid.rows)))
                };
                let Some(path) = path else {
                    continue;
                };
                let points = std::iter::once(anchor_a)
                    .chain(path.into_iter().map(|cell| grid.point(cell)))
                    .chain(std::iter::once(anchor_b))
                    .collect();
                let owners = [a.agent.id.as_str(), b.agent.id.as_str()];
                let pulled = visibility.pull(points, owners);
                let points = visibility.smooth(&pulled, owners);
                routes.push(Route {
                    pair: pair.clone(),
                    points,
                });
            }
        }
        *cache = Cache {
            geometry,
            pairs,
            size,
            routes: routes.into(),
        };
        cache.routes.clone()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::swarm_layout::LayoutCache;
    use beale_contracts::swarm::execution::LineageAgent;
    fn intersects(a: [f32; 2], b: [f32; 2], rect: Rect) -> bool {
        let (mut low, mut high) = (0.0_f32, 1.0_f32);
        for axis in 0..2 {
            let delta = b[axis] - a[axis];
            if delta.abs() < 0.001 {
                if a[axis] <= rect.min[axis] || a[axis] >= rect.max[axis] {
                    return false;
                }
            } else {
                let first = (rect.min[axis] - a[axis]) / delta;
                let last = (rect.max[axis] - a[axis]) / delta;
                low = low.max(first.min(last));
                high = high.min(first.max(last));
            }
        }
        low < high && high > 0.0 && low < 1.0
    }
    #[test]
    fn ordinary_swarm_uses_straight_spokes_and_smooth_curves_for_existing_messages() {
        let state = crate::visual_preview::fixture("session-swarm-graph-busy");
        let snapshot = crate::swarm_graph::current_execution(&state).unwrap();
        let viewport = [1328.0, 770.0];
        let layout = LayoutCache::default().layout(
            "session-example",
            &snapshot.lineage,
            &snapshot.conversations,
            viewport,
            None,
        );
        let routes = RouteCache::default().routes(
            &layout.nodes,
            &snapshot.conversations,
            viewport[0],
            layout.height,
        );
        assert_eq!(routes.len(), snapshot.conversations.len());
        assert!(
            routes
                .iter()
                .filter(|route| route.points.len() == 2)
                .count()
                >= 20
        );
        assert!(routes.iter().any(|route| route.points.len() > 2));
        assert!(
            !routes
                .iter()
                .any(|route| route.pair.contains(&"agent-example-main".to_owned()))
        );
        for route in routes.iter() {
            for p in route.points.windows(3) {
                let a = [p[1][0] - p[0][0], p[1][1] - p[0][1]];
                let b = [p[2][0] - p[1][0], p[2][1] - p[1][1]];
                let scale = a[0].hypot(a[1]) * b[0].hypot(b[1]);
                if scale > 0.0001 {
                    assert!(
                        (a[0] * b[0] + a[1] * b[1]) / scale > 0.5,
                        "a displayed route has a sharp corner"
                    );
                }
            }
        }
    }
    #[test]
    fn a_thousand_agent_coordinator_can_reveal_every_conversation() {
        let state = crate::visual_preview::fixture("session-swarm-graph-thousand");
        let snapshot = crate::swarm_graph::current_execution(&state).unwrap();
        let viewport = [1328.0, 770.0];

        let layout = LayoutCache::default().layout(
            "session-example",
            &snapshot.lineage,
            &snapshot.conversations,
            viewport,
            None,
        );
        let cache = RouteCache::default();
        let started = std::time::Instant::now();
        let routes = cache.routes(
            &layout.nodes,
            &snapshot.conversations,
            viewport[0],
            layout.height,
        );
        assert_eq!(routes.len(), 998);
        assert_eq!(layout.height, viewport[1]);
        for route in routes.iter() {
            for point in &route.points {
                assert!(
                    point[0] >= 0.0
                        && point[0] <= viewport[0]
                        && point[1] >= 0.0
                        && point[1] <= viewport[1]
                );
            }
        }
        assert!(Rc::ptr_eq(
            &routes,
            &cache.routes(
                &layout.nodes,
                &snapshot.conversations,
                viewport[0],
                layout.height
            )
        ));
        eprintln!("Synthetic 1000-agent route build: {:?}", started.elapsed());
    }
    #[test]
    fn straight_and_curved_routes_stay_clear_of_every_hexagon() {
        for (width, zoom) in [
            (260.0, 0.6),
            (260.0, 1.6),
            (450.0, 1.0),
            (1250.0, 0.6),
            (1250.0, 1.0),
            (1250.0, 1.6),
        ] {
            let agents = (0..25)
                .map(|id| LineageAgent {
                    id: format!("agent-example-{id}"),
                    parent_agent_id: if id == 0 {
                        None
                    } else {
                        Some("agent-example-0".into())
                    },
                    role: if id == 0 { "orchestrator" } else { "worker" }.into(),
                    status: "completed".into(),
                })
                .collect::<Vec<_>>();
            let mut conversations = (1..25)
                .map(|id| Conversation {
                    agent_a: "agent-example-0".into(),
                    agent_b: format!("agent-example-{id}"),
                    message_count: 2,
                    last_sequence: id as u64,
                })
                .collect::<Vec<_>>();
            conversations.extend(
                [(1, 2), (3, 17), (5, 22), (9, 10)].map(|(a, b)| Conversation {
                    agent_a: format!("agent-example-{a}"),
                    agent_b: format!("agent-example-{b}"),
                    message_count: 1,
                    last_sequence: 30,
                }),
            );
            let layout = LayoutCache::default().layout(
                "session-example",
                &agents,
                &conversations,
                [width, 720.0],
                Some(zoom),
            );
            let cache = RouteCache::default();
            let routes = cache.routes(&layout.nodes, &conversations, width, layout.height);
            assert_eq!(routes.len(), conversations.len(), "width {width}");
            for route in routes.iter() {
                for pair in route.points.windows(2) {
                    assert!(
                        !obstacles(&layout.nodes, 0.0)
                            .iter()
                            .any(|rect| intersects(pair[0], pair[1], *rect)),
                        "route {:?} crosses an agent or label at width {width}",
                        route.pair
                    );
                }
            }
            assert!(Rc::ptr_eq(
                &routes,
                &cache.routes(&layout.nodes, &conversations, width, layout.height)
            ));
        }
    }
}
