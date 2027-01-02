//! Components turned in space: their pieces and connectors together, and
//! parts laid on a pipe, risers too (issue #830); and the geometry kept
//! from one edit to the next (#829, #841).

use cc_engine::Session;
use cc_geom::ModelGeometry;
use glam::DVec3;
use serde_json::{Value, json};

fn run(s: &mut Session, name: &str, args: Value) -> Value {
    s.execute(name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn id(v: &Value) -> u64 {
    v["id"].as_u64().unwrap()
}

/// A valve body 0.3 long (x), 0.1 wide and 0.2 high, its axis 0.05 up, a
/// connector at each end.
fn valve(s: &mut Session) {
    run(s, "component_create", json!({"name": "Valve", "kind": "Plumbing"}));
    run(
        s,
        "component_piece_add",
        json!({"type": "Valve", "plane": "plan", "start": 0, "end": 0.2, "points":
               [{"u": -0.15, "v": -0.05}, {"u": 0.15, "v": -0.05}, {"u": 0.15, "v": 0.05}, {"u": -0.15, "v": 0.05}]}),
    );
    // The box it started from.
    run(s, "component_piece_delete", json!({"type": "Valve", "index": 0}));
    for (x, direction) in [(-0.15, "left"), (0.15, "right")] {
        run(
            s,
            "component_connector_add",
            json!({"type": "Valve", "x": x, "z": 0.05, "direction": direction, "diameter": 0.032}),
        );
    }
}

/// The box around an element's solids.
fn bounds(s: &mut Session, id: u64) -> (DVec3, DVec3) {
    let solids = &s.geometry().solids;
    let verts = solids.iter().filter(|x| x.element.0 == id).flat_map(|x| x.faces.iter().flat_map(|f| f.verts.clone()));
    verts.fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

fn connectors(s: &mut Session, id: u64) -> Vec<(DVec3, DVec3)> {
    let p = s.project();
    let e = p.element(cc_core::ElementId(id)).unwrap();
    cc_geom::component_connectors(p, e).into_iter().map(|k| (k.point, k.direction)).collect()
}

fn near(a: DVec3, b: [f64; 3]) {
    assert!(a.distance(DVec3::from_array(b)) < 1e-9, "{a} is not {b:?}");
}

#[test]
fn a_component_tilts_with_its_connectors() {
    let mut s = Session::default();
    valve(&mut s);
    // Its Z along world x: its X then points down.
    let v = id(&run(&mut s, "component_place", json!({"type": "Valve", "position": [1, 2], "axis": "x"})));
    let (lo, hi) = bounds(&mut s, v);
    near(lo, [1.0, 1.95, -0.15]);
    near(hi, [1.2, 2.05, 0.15]);
    let ends = connectors(&mut s, v);
    near(ends[1].0, [1.05, 2.0, -0.15]);
    near(ends[1].1, [0.0, 0.0, -1.0]);
    // The turn back leaves an upright component, with no axis.
    run(&mut s, "elements_rotate", json!({"ids": [v], "angle": -90, "axis": "y"}));
    let c = run(&mut s, "element_get", json!({"id": v}));
    assert!(c["params"]["axis"].is_null(), "{c}");
    assert!(c["params"]["rotation_deg"].as_f64().unwrap().abs() < 1e-6, "{c}");
    let (lo, hi) = bounds(&mut s, v);
    near(lo, [0.85, 1.95, 0.0]);
    near(hi, [1.15, 2.05, 0.2]);
}

#[test]
fn a_tilted_component_turns_mirrors_and_is_saved() {
    let mut s = Session::default();
    valve(&mut s);
    let v = id(&run(&mut s, "component_place", json!({"type": "Valve", "position": [1, 0], "axis": [1, 0, 1]})));
    let before = connectors(&mut s, v);
    // A quarter turn in plan about the origin, as any element.
    run(&mut s, "elements_rotate", json!({"ids": [v], "angle": 90, "center": [0, 0]}));
    for (b, a) in before.iter().zip(connectors(&mut s, v)) {
        near(a.0, [-b.0.y, b.0.x, b.0.z]);
        near(a.1, [-b.1.y, b.1.x, b.1.z]);
    }
    // Mirrored across x = 0.
    let before = connectors(&mut s, v);
    run(&mut s, "elements_mirror", json!({"ids": [v], "axis": [[0, 0], [0, 1]]}));
    for (b, a) in before.iter().zip(connectors(&mut s, v)) {
        near(a.0, [-b.0.x, b.0.y, b.0.z]);
        near(a.1, [-b.1.x, b.1.y, b.1.z]);
    }
    let text = cc_core::to_ron(s.project()).unwrap();
    let (back, repairs) = cc_core::from_ron_with_repairs(&text).unwrap();
    assert_eq!(repairs, 0);
    let of = |p: &cc_core::Project| p.element(cc_core::ElementId(v)).unwrap().kind.clone();
    assert_eq!(format!("{:?}", of(&back)), format!("{:?}", of(s.project())));
}

#[test]
fn only_components_tilt() {
    let mut s = Session::default();
    valve(&mut s);
    let w = id(&run(&mut s, "wall_create", json!({"start": [0, 0], "end": [4, 0]})));
    let v = id(&run(&mut s, "component_place", json!({"type": "Valve", "position": [1, 2]})));
    assert!(s.execute("elements_rotate", json!({"ids": [w], "angle": 90, "axis": "x"})).is_err());
    assert!(s.execute("elements_rotate", json!({"ids": [v], "angle": 90, "axis": [0, 0, 0]})).is_err());
    assert!(s.execute("component_place", json!({"type": "Valve", "position": [0, 0], "axis": "w"})).is_err());
    let out = run(&mut s, "elements_rotate", json!({"ids": [w, v], "angle": 90, "axis": "x"}));
    assert_eq!((&out["changed"], &out["skipped"]), (&json!([v]), &json!([w])));
}

/// A valve on a pipe, on a riser and on a sloped pipe: its two connectors
/// are on the pipe's axis.
#[test]
fn a_part_is_laid_on_a_pipe() {
    let mut s = Session::default();
    valve(&mut s);
    let t = id(&run(&mut s, "pipe_type_create", json!({"series": "EU-PVCU-1452-PN10", "size": "d32"})));
    let flat = json!({"start": [0, 0], "end": [0, 4], "offset": 0.5, "type": t});
    let riser = json!({"start": [3, 0], "offset": 0.5, "end_offset": 2.5, "type": t});
    let sloped = json!({"start": [6, 0], "end": [9, 4], "offset": 0.5, "end_offset": 3.0, "type": t});
    for (pipe, at, height) in [(flat, [0.1, 2.0], None), (riser, [3.0, 0.0], Some(1.5)), (sloped, [7.5, 2.0], None)] {
        let p = id(&run(&mut s, "pipe_create", pipe));
        let mut args = json!({"type": "Valve", "position": at, "along_pipe": p});
        if let Some(h) = height {
            args["base_offset"] = json!(h);
        }
        let v = id(&run(&mut s, "component_place", args));
        let g = s.geometry().segments[&cc_core::ElementId(p)].clone();
        let u = (g.b - g.a).normalize();
        let ends = connectors(&mut s, v);
        for (point, direction) in &ends {
            let off = *point - g.a;
            assert!((off - u * off.dot(u)).length() < 1e-9, "{point} is off the pipe");
            assert!((direction.dot(u).abs() - 1.0).abs() < 1e-9, "{direction} is not along {u}");
        }
        let middle = (ends[0].0 + ends[1].0) * 0.5;
        if let Some(h) = height {
            assert!((middle.z - h).abs() < 1e-9, "{middle}");
        } else {
            assert!(middle.truncate().distance(((g.a + g.b) * 0.5).truncate()) < 0.01, "{middle}");
        }
    }
}

/// Whatever the edit, the geometry kept from the one before is the one a
/// new build gives.
#[test]
fn kept_components_are_those_of_a_new_build() {
    let mut s = Session::default();
    valve(&mut s);
    let check = |s: &mut Session, what: &str| {
        let fresh = ModelGeometry::build(s.project());
        let kept = s.geometry();
        assert_eq!(format!("{:?}", kept.solids), format!("{:?}", fresh.solids), "{what}");
        assert_eq!(format!("{:?}", kept.components), format!("{:?}", fresh.components), "{what}");
    };
    let mut ids = Vec::new();
    for x in 0..4 {
        ids.push(id(&run(&mut s, "component_place", json!({"type": "Valve", "position": [x, 0]}))));
        check(&mut s, "placed");
    }
    run(&mut s, "elements_move", json!({"ids": [ids[1]], "delta": [0, 1]}));
    check(&mut s, "moved");
    run(&mut s, "elements_rotate", json!({"ids": [ids[2]], "angle": 30, "axis": "x"}));
    check(&mut s, "tilted");
    run(
        &mut s,
        "component_piece_add",
        json!({"type": "Valve", "plane": "plan", "start": 0.2, "end": 0.3, "points":
               [{"u": 0, "v": 0}, {"u": 0.05, "v": 0}, {"u": 0, "v": 0.05}]}),
    );
    check(&mut s, "type changed");
    let level = s.project().levels[0].name.clone();
    run(&mut s, "level_set", json!({"level": level, "elevation": 0.4}));
    check(&mut s, "level raised");
    run(&mut s, "elements_delete", json!({"ids": [ids[0]]}));
    check(&mut s, "deleted");
    run(&mut s, "undo", json!({}));
    check(&mut s, "undone");
}

/// IFC keeps where a tilted component is, coming back too.
#[test]
fn a_tilted_component_goes_through_ifc() {
    let mut s = Session::default();
    valve(&mut s);
    let v = id(&run(
        &mut s,
        "component_place",
        json!({"type": "Valve", "position": [1, 2], "axis": [1, 2, 2], "rotation": 20}),
    ));
    let before = bounds(&mut s, v);
    let text = cc_ifc::export(s.project(), &Default::default());
    let (back, _) = cc_ifc::import(&text, cc_core::Project::from_template()).unwrap();
    let geom = ModelGeometry::build(&back);
    let verts = geom.solids.iter().flat_map(|x| x.faces.iter().flat_map(|f| f.verts.clone()));
    let after = verts.fold((DVec3::INFINITY, DVec3::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
    assert!(before.0.distance(after.0) < 1e-4 && before.1.distance(after.1) < 1e-4, "{before:?} {after:?}");
}
