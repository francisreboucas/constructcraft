//! Runs that stay joined when one of them, or a component they end on,
//! moves (#831): pipes of one system, conduits, cable trays and lightning
//! conductors.
//!
//! A moved run carries its line. The runs joined to it keep their
//! directions: one that turns away from it only gets longer or shorter, up
//! to where the two lines now cross; one in line with it, or a riser at its
//! end, moves sideways with it, and so on along the network. A run never
//! drags the run it ends on the middle of. Pinned runs stay, and so does
//! the joint of a run with a component that does not move.

use cc_core::{Category, EditCtx, Element, ElementId, ElementKind, MepSegment, Project, SystemId};
use cc_geom::mep_net::{ATTACH, TOL};
use glam::{DVec2, DVec3};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Two runs nearer to parallel than this (the sine of the angle) have no crossing to follow.
const PARALLEL: f64 = 0.1;
/// Shortest run left by following another, meters.
const SHORTEST: f64 = 0.01;

/// A run in the world, as it was before the edit.
struct Run {
    id: ElementId,
    group: (Category, Option<SystemId>),
    a: DVec3,
    b: DVec3,
    /// Direction in plan; `None` for a riser.
    dir: Option<DVec2>,
    pinned: bool,
}

impl Run {
    fn ends(&self) -> [DVec3; 2] {
        [self.a, self.b]
    }

    /// Whether `p` lies on the run between its ends.
    fn through(&self, p: DVec3) -> bool {
        let d = self.b - self.a;
        let length = d.length();
        if length < 1e-9 || self.a.distance(p) <= TOL || self.b.distance(p) <= TOL {
            return false;
        }
        let t = (p - self.a).dot(d) / (length * length);
        (0.0..=1.0).contains(&t) && (self.a + d * t).distance(p) <= TOL
    }

    /// How far this run must move in plan to stay joined to one that moved
    /// by `by` and runs along `dir` there (`None`: a riser, or a component).
    fn dragged(&self, by: DVec2, dir: Option<DVec2>) -> DVec2 {
        let across = |v: DVec2, u: DVec2| v - u * v.dot(u);
        match (self.dir, dir) {
            // A riser goes where the line goes; along it, the line gets longer or shorter instead.
            (None, Some(v)) => across(by, v),
            (None, None) => by,
            (Some(u), None) => across(by, u),
            (Some(u), Some(v)) if u.perp_dot(v).abs() < PARALLEL => across(by, u),
            (Some(_), Some(_)) => DVec2::ZERO,
        }
    }
}

/// A point of a component where runs end, and how far it moves.
struct Anchor {
    point: DVec3,
    by: DVec2,
}

fn group(kind: &ElementKind, s: &MepSegment) -> Option<(Category, Option<SystemId>)> {
    match kind {
        ElementKind::Pipe(_) => Some((Category::Pipe, s.system())),
        ElementKind::Conduit(_) => Some((Category::Conduit, None)),
        ElementKind::CableTray(_) => Some((Category::CableTray, None)),
        ElementKind::LightningConductor(_) => Some((Category::LightningConductor, None)),
        _ => None,
    }
}

/// The runs to change so the network stays joined, with their new segments:
/// the runs in `moved` and the components in `moved` move by `by` in plan;
/// `pulled` are points of runs in `moved` that move by their own distance
/// instead (an end set on its own). Runs in `moved` are given only when
/// they end elsewhere than where the move alone takes them.
fn follow(p: &Project, moved: &BTreeSet<ElementId>, by: DVec2, pulled: &[Anchor]) -> Vec<(ElementId, MepSegment)> {
    let runs: Vec<Run> = p
        .elements
        .values()
        .filter_map(|e| {
            let s = e.as_segment()?;
            let (a, b) = s.points(p.level_elevation(e.level));
            (a.is_finite() && b.is_finite()).then(|| Run {
                id: e.id,
                group: group(&e.kind, s).unwrap_or((e.category(), None)),
                a,
                b,
                dir: (!s.is_vertical()).then(|| (s.end - s.start).normalize_or_zero()),
                pinned: p.is_pinned(e.id),
            })
        })
        .collect();
    if runs.is_empty() {
        return Vec::new();
    }
    let alone = !pulled.is_empty();
    let mut anchors: Vec<Anchor> = pulled.iter().map(|a| Anchor { ..*a }).collect();
    for e in p.elements.values().filter(|e| matches!(e.kind, ElementKind::Component(_))) {
        let by = if moved.contains(&e.id) { by } else { DVec2::ZERO };
        anchors.extend(cc_geom::component_connectors(p, e).into_iter().map(|k| Anchor { point: k.point, by }));
    }
    let meets =
        |a: &Anchor, q: DVec3| a.point.truncate().distance(q.truncate()) <= ATTACH && (a.point.z - q.z).abs() <= ATTACH;
    let fixed =
        |r: &Run| r.pinned || r.ends().iter().any(|q| anchors.iter().any(|a| a.by == DVec2::ZERO && meets(a, *q)));

    // How far each run's line moves, from the moved ones along the network.
    let mut shift: BTreeMap<usize, DVec2> = BTreeMap::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    for (i, r) in runs.iter().enumerate() {
        if moved.contains(&r.id) {
            shift.insert(i, if alone { DVec2::ZERO } else { by });
            if !alone {
                queue.push_back(i);
            }
        }
    }
    let mut touched: BTreeSet<usize> = shift.keys().copied().collect();
    for a in anchors.iter().filter(|a| a.by != DVec2::ZERO) {
        for (i, r) in runs.iter().enumerate() {
            if shift.contains_key(&i) || !r.ends().iter().any(|q| meets(a, *q)) {
                continue;
            }
            touched.insert(i);
            let d = r.dragged(a.by, None);
            if d.length() > 1e-9 && !fixed(r) {
                shift.insert(i, d);
                queue.push_back(i);
            }
        }
    }
    while let Some(i) = queue.pop_front() {
        let (Some(x), Some(&by)) = (runs.get(i), shift.get(&i)) else { continue };
        touched.insert(i);
        for (j, r) in runs.iter().enumerate() {
            if shift.contains_key(&j) || r.group != x.group {
                continue;
            }
            let joined = r.ends().iter().any(|q| x.a.distance(*q) <= TOL || x.b.distance(*q) <= TOL || x.through(*q));
            if !joined {
                continue;
            }
            let d = r.dragged(by, x.dir);
            if d.length() > 1e-9 && !fixed(r) {
                shift.insert(j, d);
                queue.push_back(j);
            }
        }
    }

    // Where each joint of the runs touched goes, in plan.
    let of = |i: usize| shift.get(&i).copied().unwrap_or(DVec2::ZERO);
    let mut ends: BTreeMap<(usize, usize), DVec2> = BTreeMap::new();
    let mut tees: Vec<(usize, usize, usize)> = Vec::new();
    let mut points: Vec<(DVec3, (Category, Option<SystemId>))> = Vec::new();
    for &i in &touched {
        let Some(x) = runs.get(i) else { continue };
        points.extend(x.ends().map(|q| (q, x.group)));
        for r in runs.iter().filter(|r| r.group == x.group) {
            points.extend(r.ends().into_iter().filter(|q| x.through(*q)).map(|q| (q, x.group)));
        }
    }
    for (point, group) in points {
        let mut at: Vec<(usize, usize)> = Vec::new();
        let mut through: Vec<usize> = Vec::new();
        for (j, r) in runs.iter().enumerate().filter(|(_, r)| r.group == group) {
            match r.ends().iter().position(|q| q.distance(point) <= TOL) {
                Some(k) => at.push((j, k)),
                None if r.through(point) => through.push(j),
                None => {}
            }
        }
        if at.iter().all(|k| ends.contains_key(k)) {
            continue;
        }
        let here = point.truncate();
        // The runs that meet here: what they are on the middle of first, then those moved by hand.
        let mut members: Vec<usize> = through.iter().copied().chain(at.iter().map(|k| k.0)).collect();
        members.sort_by_key(|j| {
            let own = runs.get(*j).is_some_and(|r| moved.contains(&r.id));
            (!through.contains(j), !own, of(*j) == DVec2::ZERO)
        });
        let on_line = |j: &usize, q: DVec2| match runs.get(*j) {
            Some(Run { dir: Some(u), .. }) => (q - here - of(*j)).perp_dot(*u).abs() <= TOL,
            _ => (q - here - of(*j)).length() <= TOL,
        };
        let riser = members.iter().find(|j| runs.get(**j).is_some_and(|r| r.dir.is_none()));
        let anchor = anchors.iter().find(|a| meets(a, point)).map(|a| here + a.by);
        let crossing = || {
            let lines: Vec<(DVec2, DVec2)> =
                members.iter().filter_map(|j| Some((here + of(*j), runs.get(*j)?.dir?))).collect();
            let &(o, u) = lines.first()?;
            let &(q, v) = lines.iter().find(|(_, v)| u.perp_dot(*v).abs() >= PARALLEL)?;
            Some(o + u * ((q - o).perp_dot(v) / u.perp_dot(v)))
        };
        let sideways = || members.iter().map(|j| of(*j)).find(|d| *d != DVec2::ZERO).unwrap_or(DVec2::ZERO);
        let to = match (anchor, riser) {
            // A component's connector holds its runs, unless they were taken off it.
            (Some(q), _) if q != here || members.iter().all(|j| on_line(j, q)) => q,
            (_, Some(j)) => here + of(*j),
            _ => crossing().unwrap_or_else(|| here + sideways()),
        };
        for &(j, k) in &at {
            if runs.get(j).is_some_and(|r| !r.pinned) {
                ends.insert((j, k), to);
                tees.extend(through.iter().map(|t| (j, k, *t)));
            }
        }
    }

    // The new segments; one that would vanish stays as the move alone leaves it.
    let mut out: BTreeMap<usize, MepSegment> = BTreeMap::new();
    for (i, r) in runs.iter().enumerate() {
        let Some(old) = p.element(r.id).and_then(|e| e.as_segment()) else { continue };
        let plain = MepSegment { start: old.start + of(i), end: old.end + of(i), ..old.clone() };
        let (start, end) = (ends.get(&(i, 0)), ends.get(&(i, 1)));
        if start.is_none() && end.is_none() {
            continue;
        }
        let mut new = plain.clone();
        new.start = start.copied().unwrap_or(plain.start);
        new.end = end.copied().unwrap_or(plain.end);
        let valid = if r.dir.is_none() {
            // A riser keeps standing.
            let moved = if (new.start - plain.start).length() > 1e-9 { new.start } else { new.end };
            (new.start, new.end) = (moved, moved);
            true
        } else {
            new.plan_length() >= SHORTEST
        };
        out.insert(i, if valid && new.start.is_finite() && new.end.is_finite() { new } else { plain });
    }
    // A branch ends at the height its sloped main has there now.
    for (j, k, t) in tees {
        let Some((main, level)) = runs
            .get(t)
            .filter(|r| r.dir.is_some())
            .and_then(|r| p.element(r.id))
            .and_then(|e| Some((out.get(&t).cloned().or_else(|| e.as_segment().cloned())?, e.level)))
        else {
            continue;
        };
        if main.rise().abs() < 1e-9 || runs.get(j).is_some_and(|r| r.dir.is_none() && moved.contains(&r.id)) {
            continue;
        }
        let own = runs.get(j).and_then(|r| p.element(r.id)).map(|e| e.level);
        let (Some(own), Some(branch)) = (own, out.get_mut(&j)) else { continue };
        let q = if k == 0 { branch.start } else { branch.end };
        let axis = main.end - main.start;
        let f = ((q - main.start).dot(axis) / axis.length_squared().max(1e-18)).clamp(0.0, 1.0);
        let z = p.level_elevation(level) + main.start_offset + main.rise() * f - p.level_elevation(own);
        *(if k == 0 { &mut branch.start_offset } else { &mut branch.end_offset }) = z;
    }
    out.into_iter()
        .filter_map(|(i, new)| {
            let r = runs.get(i)?;
            let old = p.element(r.id)?.as_segment()?;
            let shifted = if moved.contains(&r.id) { of(i) } else { DVec2::ZERO };
            let same = (new.start - old.start - shifted).length() < 1e-9
                && (new.end - old.end - shifted).length() < 1e-9
                && (new.start_offset - old.start_offset).abs() < 1e-9
                && (new.end_offset - old.end_offset).abs() < 1e-9;
            (!same && !r.pinned).then_some((r.id, new))
        })
        .collect()
}

/// The runs to change so those joined to what moves by `by` in plan (runs
/// and components, `ids`) stay joined to it, before the move. Apply them
/// with [`apply`] after it.
pub(crate) fn followers(p: &Project, ids: &[ElementId], by: DVec2) -> Vec<(ElementId, MepSegment)> {
    let moved: BTreeSet<ElementId> = ids.iter().copied().collect();
    let carries = |id: &ElementId| {
        p.element(*id).is_some_and(|e| e.as_segment().is_some() || matches!(e.kind, ElementKind::Component(_)))
    };
    if by.length() < 1e-9 || !by.is_finite() || !ids.iter().any(carries) {
        return Vec::new();
    }
    follow(p, &moved, by, &[])
}

/// The runs to change so those joined to the ends of run `id` stay joined
/// when its segment becomes `new`.
pub(crate) fn followers_of_ends(p: &Project, id: ElementId, new: &MepSegment) -> Vec<(ElementId, MepSegment)> {
    let Some((e, old)) = p.element(id).and_then(|e| Some((e, e.as_segment()?))) else { return Vec::new() };
    let (a, b) = old.points(p.level_elevation(e.level));
    let pulled: Vec<Anchor> = [(a, new.start - old.start), (b, new.end - old.end)]
        .into_iter()
        .filter(|(_, by)| by.length() > 1e-9 && by.is_finite())
        .map(|(point, by)| Anchor { point, by })
        .collect();
    if pulled.is_empty() {
        return Vec::new();
    }
    let mut out = follow(p, &BTreeSet::from([id]), DVec2::ZERO, &pulled);
    // The run itself goes where it was asked to.
    out.retain(|(x, _)| *x != id);
    out
}

/// The runs to change so those joined to `element` stay joined to it in
/// plan when its parameters become `kind`.
pub(crate) fn followers_of_change(p: &Project, element: &Element, kind: &ElementKind) -> Vec<(ElementId, MepSegment)> {
    match (&element.kind, kind) {
        (ElementKind::Component(old), ElementKind::Component(new)) => {
            followers(p, &[element.id], new.position - old.position)
        }
        _ => {
            let new = Element { kind: kind.clone(), ..element.clone() };
            new.as_segment().map_or_else(Vec::new, |run| followers_of_ends(p, element.id, run))
        }
    }
}

/// Give the runs their new segments; their valves stay where they were (the
/// supports hanging from them do by themselves).
pub(crate) fn apply(e: &mut EditCtx, changes: Vec<(ElementId, MepSegment)>) -> Vec<ElementId> {
    let mut changed = Vec::new();
    for (id, new) in changes {
        let Some(old) = e.project().element(id).and_then(|x| x.as_segment()).cloned() else { continue };
        let axis = new.end - new.start;
        // How much farther along the run everything on it is now.
        let gained = axis.try_normalize().map_or(0.0, |u| (old.start - new.start).dot(u));
        let valves: Vec<(ElementId, f64)> = e.project().valves_of(id).map(|(x, v)| (x.id, v.at)).collect();
        let length = new.length();
        let Some(run) = e.element_mut(id).and_then(|x| x.as_segment_mut()) else { continue };
        *run = new;
        changed.push(id);
        for (valve, at) in valves {
            if let Some(ElementKind::Valve(v)) = e.element_mut(valve).map(|x| &mut x.kind) {
                v.at = (at + gained).clamp(0.0, length);
            }
        }
    }
    changed
}
