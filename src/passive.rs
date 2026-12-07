use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

use serde_json::Value;

use crate::{build::Build, build_screen::Bounds};

const OFFSETS: [(f32, f32); 12] = [
    (1.0, 0.0),
    (0.866, 0.5),
    (0.5, 0.866),
    (0.0, 1.0),
    (-0.5, 0.866),
    (-0.866, 0.5),
    (-1.0, 0.0),
    (-0.866, -0.5),
    (-0.5, -0.866),
    (0.0, -1.0),
    (0.5, -0.866),
    (0.866, -0.5),
];
const RADII: [i32; 13] = [4, 5, 6, 8, 10, 12, 15, 18, 22, 27, 33, 40, 48];

#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
}

impl Point {
    fn near(self, other: Self, limit: f32) -> bool {
        (self.x - other.x).abs() <= limit && (self.y - other.y).abs() <= limit
    }
}

struct Node {
    point: Point,
    name: String,
    start: bool,
    planned: bool,
    neighbours: Vec<usize>,
}

pub struct PassivePath {
    nodes: Vec<Node>,
}

pub struct Target {
    pub name: String,
    pub bounds: Bounds,
}

impl PassivePath {
    pub fn load(build: &Build, pob: &Path) -> Option<Self> {
        let wanted: HashSet<_> = build.planner["passives"]
            .as_array()?
            .iter()
            .filter_map(|node| {
                if !matches!(node["weapon_set"].as_u64(), None | Some(0)) {
                    return None;
                }
                node.as_str().or_else(|| node["id"].as_str())
            })
            .collect();
        if wanted.len() < 4 || wanted.len() > 200 {
            return None;
        }
        let trees = pob.join("TreeData");
        let version = if let Some(version) = build.tree_version.as_deref() {
            if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit() || b == b'_') {
                return None;
            }
            trees.join(version)
        } else {
            fs::read_dir(&trees)
                .ok()?
                .filter_map(|entry| {
                    let path = entry.ok()?.path();
                    let (major, minor) = path.file_name()?.to_str()?.split_once('_')?;
                    let order = (major.parse::<u16>().ok()?, minor.parse::<u16>().ok()?);
                    path.join("tree.json").is_file().then_some((order, path))
                })
                .max_by_key(|(version, _)| *version)?
                .1
        };
        let tree: Value =
            serde_json::from_slice(&fs::read(version.join("tree.json")).ok()?).ok()?;
        let raw = tree["nodes"].as_object()?;
        let mut order = Vec::new();
        let mut needed = HashSet::new();
        for (id, node) in raw {
            if node["stringId"]
                .as_str()
                .is_some_and(|key| wanted.contains(key))
                && node["ascendancyName"].is_null()
            {
                needed.insert(id.parse::<u16>().ok()?);
            }
        }
        // Include one hop off the plan. A character can already have allocated an off-plan node.
        for (id, node) in raw {
            let Ok(id) = id.parse::<u16>() else {
                continue;
            };
            let connections: Vec<_> = linked(node).collect();
            if needed.contains(&id) || connections.iter().any(|item| needed.contains(item)) {
                order.push(id);
                order.extend(connections);
            }
        }
        order.sort_unstable();
        order.dedup();
        order.retain(|id| {
            raw.get(&id.to_string())
                .is_some_and(|node| coordinates(&tree, node).is_some())
        });
        let index: HashMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(index, &id)| (id, index))
            .collect();
        let mut nodes = Vec::with_capacity(order.len());
        for &id in &order {
            let value = raw.get(&id.to_string())?;
            let point = coordinates(&tree, value)?;
            let name = value["name"].as_str()?.to_owned();
            let start = value["classStartIndex"].is_number()
                || value["isClassStartNode"].as_bool() == Some(true)
                || (name.len() > 2 && name.bytes().all(|byte| byte.is_ascii_uppercase()));
            nodes.push(Node {
                point,
                planned: needed.contains(&id) && !start,
                start,
                name,
                neighbours: linked(value)
                    .filter_map(|key| index.get(&key).copied())
                    .collect(),
            });
        }
        for i in 0..nodes.len() {
            for neighbour in nodes[i].neighbours.clone() {
                if !nodes[neighbour].neighbours.contains(&i) {
                    nodes[neighbour].neighbours.push(i);
                }
            }
        }
        Some(Self { nodes })
    }

    pub fn target(&self, width: i32, height: i32, pixels: &[u8]) -> Option<Target> {
        let image = TreeImage {
            width,
            height,
            pixels,
        };
        let rings = image.rings();
        let planned: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| node.planned)
            .map(|node| node.point)
            .collect();
        let view = register(&planned, &rings)?;
        let mut found = None;
        for node in self.nodes.iter().filter(|node| node.planned) {
            let p = view.screen(node.point);
            let Some(ring) = rings
                .iter()
                .find(|ring| ring.center.near(p, ring.radius as f32 * 0.4 + 3.0))
            else {
                continue;
            };
            if image.allocated(ring.center, ring.radius, false) {
                continue;
            }
            if !node.neighbours.iter().any(|&i| {
                let parent = &self.nodes[i];
                image.allocated(view.screen(parent.point), ring.radius, parent.start)
            }) {
                continue;
            }
            // A second frontier node can legitimately be available. Either is on the linked plan.
            if found
                .as_ref()
                .is_none_or(|(distance, _): &(f32, Target)| p.y < *distance)
            {
                let extent = ring.radius + 3;
                found = Some((
                    p.y,
                    Target {
                        name: node.name.clone(),
                        bounds: Bounds {
                            left: p.x as i32 - extent,
                            top: p.y as i32 - extent,
                            right: p.x as i32 + extent,
                            bottom: p.y as i32 + extent,
                        },
                    },
                ));
            }
        }
        found.map(|(_, target)| target)
    }
}

fn coordinates(tree: &Value, node: &Value) -> Option<Point> {
    let group = node["group"].as_u64()? as usize;
    let orbit = node["orbit"].as_u64()? as usize;
    let orbit_index = node["orbitIndex"].as_u64()? as usize;
    let center = tree["groups"].get(group.checked_sub(1)?)?;
    let angle = tree["constants"]["orbitAnglesByOrbit"][orbit][orbit_index].as_f64()? as f32;
    let radius = tree["constants"]["orbitRadii"][orbit].as_f64()? as f32;
    Some(Point {
        x: center["x"].as_f64()? as f32 + angle.sin() * radius,
        y: center["y"].as_f64()? as f32 - angle.cos() * radius,
    })
}

fn linked(node: &Value) -> impl Iterator<Item = u16> + '_ {
    node["connections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|link| u16::try_from(link["id"].as_u64()?).ok())
}

#[derive(Clone, Copy)]
struct Ring {
    center: Point,
    radius: i32,
    coverage: u8,
}

struct TreeImage<'a> {
    width: i32,
    height: i32,
    pixels: &'a [u8],
}

impl TreeImage<'_> {
    fn pixel(&self, x: i32, y: i32) -> [i16; 3] {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return [0; 3];
        }
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[i + 2].into(),
            self.pixels[i + 1].into(),
            self.pixels[i].into(),
        ]
    }

    fn rings(&self) -> Vec<Ring> {
        let mask: Vec<_> = self
            .pixels
            .chunks_exact(4)
            .map(|p| {
                let (r, g, b) = (i16::from(p[2]), i16::from(p[1]), i16::from(p[0]));
                g >= 45 && g - r > 18 && b - r > 19 && b - g > -11 && b - g < 41
            })
            .collect();
        let hit = |x: i32, y: i32| mask[(y * self.width + x) as usize];
        let mut rings = Vec::new();
        let margin = RADII[RADII.len() - 1] + 6;
        for y in (margin.max(self.height / 12)..(self.height * 7 / 8).min(self.height - margin))
            .step_by(2)
        {
            for x in (margin..self.width - margin).step_by(2) {
                if hit(x, y) {
                    continue;
                }
                let [r, g, b] = self.pixel(x, y);
                if r.max(g).max(b) < 50 {
                    continue;
                }
                for radius in RADII {
                    let slack = 1 + radius / 13;
                    let touches = |dx: f32, dy: f32| {
                        ((radius - slack)..=(radius + slack)).any(|d| {
                            hit(
                                x + (dx * d as f32).round() as i32,
                                y + (dy * d as f32).round() as i32,
                            )
                        })
                    };
                    if !touches(1.0, 0.0)
                        || !touches(-1.0, 0.0)
                        || !touches(0.0, 1.0)
                        || !touches(0.0, -1.0)
                    {
                        continue;
                    }
                    let coverage = OFFSETS.iter().filter(|&&(a, b)| touches(a, b)).count() as u8;
                    if coverage < 10 {
                        continue;
                    }
                    rings.push(Ring {
                        center: Point {
                            x: x as f32,
                            y: y as f32,
                        },
                        radius,
                        coverage,
                    });
                }
            }
        }
        rings.sort_unstable_by_key(|ring| (std::cmp::Reverse(ring.coverage), ring.radius));
        let mut selected: Vec<Ring> = Vec::new();
        for ring in rings {
            if selected.iter().all(|existing| {
                !ring.center.near(
                    existing.center,
                    existing.radius.max(ring.radius) as f32 * 0.75,
                )
            }) {
                selected.push(ring);
            }
            if selected.len() > 90 {
                return Vec::new();
            }
        }
        selected
    }

    fn allocated(&self, point: Point, radius: i32, start: bool) -> bool {
        let gold = |x, y| {
            let [r, g, b] = self.pixel(x, y);
            r >= 153 && g >= 117 && r >= g + 9 && g >= b + 22
        };
        let (x, y) = (point.x.round() as i32, point.y.round() as i32);
        if start {
            return (x - 3..=x + 3)
                .flat_map(|a| (y - 3..=y + 3).map(move |b| (a, b)))
                .filter(|&(x, y)| gold(x, y))
                .count()
                >= 16;
        }
        let inner = (radius / 3).max(2);
        let rich = (x - inner..=x + inner)
            .flat_map(|a| (y - inner..=y + inner).map(move |b| (a, b)))
            .filter(|&(x, y)| {
                let [r, g, b] = self.pixel(x, y);
                let high = r.max(g).max(b);
                let low = r.min(g).min(b);
                high >= 165 && high - low >= 88
            })
            .count();
        let bright_center = rich >= (inner * inner * 2) as usize;
        OFFSETS
            .iter()
            .filter(|&&(dx, dy)| {
                (radius * 2 / 3..=radius * 4 / 3).any(|r| {
                    gold(
                        x + (dx * r as f32).round() as i32,
                        y + (dy * r as f32).round() as i32,
                    )
                })
            })
            .count()
            >= if bright_center { 3 } else { 7 }
    }
}

#[derive(Clone, Copy)]
struct View {
    scale: f32,
    shift: Point,
}

impl View {
    fn screen(self, p: Point) -> Point {
        Point {
            x: p.x * self.scale + self.shift.x,
            y: p.y * self.scale + self.shift.y,
        }
    }

    fn between(a: Point, b: Point, x: Point, y: Point) -> Option<Self> {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let (sx, sy) = (y.x - x.x, y.y - x.y);
        let magnitude = dx * dx + dy * dy;
        if magnitude < 150.0_f32.powi(2) {
            return None;
        }
        let scale = (dx * sx + dy * sy) / magnitude;
        if !(0.02..=2.0).contains(&scale)
            || (sx - dx * scale).abs() > 4.0
            || (sy - dy * scale).abs() > 4.0
        {
            return None;
        }
        Some(Self {
            scale,
            shift: Point {
                x: x.x - a.x * scale,
                y: x.y - a.y * scale,
            },
        })
    }
}

fn register(planned: &[Point], rings: &[Ring]) -> Option<View> {
    if planned.len() < 4 || rings.len() < 4 || rings.len() > 90 {
        return None;
    }
    let mut best: Option<(View, usize)> = None;
    let mut second = 0;
    let mut checked = HashSet::new();
    let mut buckets: HashMap<_, Vec<_>> = HashMap::new();
    let bucket = |p: Point| ((p.x / 12.0).floor() as i32, (p.y / 12.0).floor() as i32);
    for ring in rings {
        buckets.entry(bucket(ring.center)).or_default().push(ring);
    }
    let mut pairs = Vec::new();
    for (i, &p) in planned.iter().enumerate() {
        for &q in &planned[i + 1..] {
            let distance = (q.x - p.x).hypot(q.y - p.y);
            if (150.0..=4500.0).contains(&distance) {
                pairs.push((p, q));
            }
        }
    }
    let stride = pairs.len().div_ceil(220).max(1);
    for (p, q) in pairs.into_iter().step_by(stride) {
        for a in rings {
            for b in rings {
                let Some(view) = View::between(p, q, a.center, b.center) else {
                    continue;
                };
                let key = (
                    (view.scale * 450.0).round() as i32,
                    (view.shift.x / 5.0).round() as i32,
                    (view.shift.y / 5.0).round() as i32,
                );
                if !checked.insert(key) {
                    continue;
                }
                if checked.len() > 90_000 {
                    return None;
                }
                let matched: Vec<_> = planned
                    .iter()
                    .filter_map(|&node| {
                        let screen = view.screen(node);
                        let (x, y) = bucket(screen);
                        (x - 1..=x + 1)
                            .flat_map(|i| (y - 1..=y + 1).map(move |j| (i, j)))
                            .filter_map(|cell| buckets.get(&cell))
                            .flatten()
                            .any(|ring| screen.near(ring.center, 3.5 + ring.radius as f32 * 0.18))
                            .then_some(screen)
                    })
                    .collect();
                if matched.len() < 4 || !spread(&matched) {
                    continue;
                }
                let count = matched.len();
                match best {
                    None => best = Some((view, count)),
                    Some((previous, high)) => {
                        let same = previous.screen(p).near(view.screen(p), 12.0)
                            && (previous.scale - view.scale).abs() < view.scale * 0.04;
                        if count > high {
                            if !same {
                                second = second.max(high);
                            }
                            best = Some((view, count));
                        } else if !same {
                            second = second.max(count);
                        }
                    }
                }
            }
        }
    }
    let (view, count) = best?;
    (count >= second + 2 || (second == 0 && count >= 4)).then_some(view)
}

fn spread(points: &[Point]) -> bool {
    let a = points[0];
    points[1..].iter().any(|b| {
        points[1..]
            .iter()
            .any(|c| ((b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)).abs() >= 500.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_planned_nodes_at_screen_scale_and_position() {
        let planned = [
            Point { x: 0.0, y: 0.0 },
            Point { x: 330.0, y: 20.0 },
            Point { x: 480.0, y: 380.0 },
            Point { x: 700.0, y: 110.0 },
            Point {
                x: 1100.0,
                y: 820.0,
            },
        ];
        let view = View {
            scale: 0.24,
            shift: Point { x: 110.0, y: 350.0 },
        };
        let mut rings: Vec<_> = planned
            .iter()
            .map(|&p| Ring {
                center: view.screen(p),
                radius: 8,
                coverage: 12,
            })
            .collect();
        rings.push(Ring {
            center: Point { x: 350.0, y: 80.0 },
            radius: 8,
            coverage: 12,
        });
        let fit = register(&planned, &rings).unwrap();
        assert!(fit.screen(planned[4]).near(view.screen(planned[4]), 2.0));
        assert!(register(&planned, &rings[..3]).is_none());
    }
}
