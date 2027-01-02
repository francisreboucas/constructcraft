//! Pipe networks stay joined: pipes that follow the ones they are joined
//! to, ends that stop on a pipe's outline, branches larger than the run,
//! and fixtures that could not be connected (issues #831, #832, #834, #840).

use cc_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, name: &str, args: Value) -> Value {
    s.execute(name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn id(v: &Value) -> u64 {
    v["id"].as_u64().unwrap()
}

/// A session with a cold water system and the pipe type of `size` of the PVC-U series.
fn session(size: &str) -> (Session, u64) {
    let mut s = Session::default();
    run(&mut s, "system_create", json!({"name": "Cold", "kind": "cold_water", "code": "CW"}));
    let t = pipe_type(&mut s, size);
    (s, t)
}

fn pipe_type(s: &mut Session, size: &str) -> u64 {
    id(&run(s, "pipe_type_create", json!({"series": "EU-PVCU-1452-PN10", "size": size})))
}

fn pipe(s: &mut Session, t: u64, a: [f64; 2], b: [f64; 2]) -> u64 {
    id(&run(s, "pipe_create", json!({"start": a, "end": b, "offset": 0.5, "type": t, "system": "CW"})))
}

fn fittings(s: &mut Session) -> Vec<String> {
    let out = run(s, "mep_fittings", json!({}));
    let mut kinds: Vec<String> =
        out["fittings"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap().to_string()).collect();
    kinds.sort();
    kinds
}

/// The ends of a run in plan.
fn ends(s: &mut Session, id: u64) -> [[f64; 2]; 2] {
    let p = run(s, "element_get", json!({"id": id}))["params"].clone();
    ["start", "end"].map(|k| [0, 1].map(|i| (p[k][i].as_f64().unwrap() * 1e6).round() / 1e6))
}

/// The main along x with a corner at its end and a branch in its middle.
fn network() -> (Session, u64, u64, u64) {
    let (mut s, t) = session("d75");
    let main = pipe(&mut s, t, [0.0, 0.0], [10.0, 0.0]);
    let corner = pipe(&mut s, t, [10.0, 0.0], [10.0, 8.0]);
    let branch = pipe(&mut s, t, [5.0, 0.0], [5.0, 8.0]);
    assert_eq!(fittings(&mut s).len(), 2);
    (s, main, corner, branch)
}

#[test]
fn pipes_joined_to_a_moved_pipe_follow() {
    let (mut s, main, corner, branch) = network();
    let before = fittings(&mut s);
    let depth = s.doc.undo_depth();
    let out = run(&mut s, "elements_move", json!({"ids": [main], "delta": [0, -1]}));
    assert_eq!(out["changed"].as_array().unwrap().len(), 3);
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo step");
    assert_eq!(ends(&mut s, main), [[0.0, -1.0], [10.0, -1.0]]);
    assert_eq!(ends(&mut s, corner), [[10.0, -1.0], [10.0, 8.0]]);
    assert_eq!(ends(&mut s, branch), [[5.0, -1.0], [5.0, 8.0]]);
    assert_eq!(fittings(&mut s), before);
    // Along itself too: the corner moves with the end, the branch stays on the main.
    run(&mut s, "elements_move", json!({"ids": [main], "delta": [2, 0]}));
    assert_eq!(fittings(&mut s), before);
}

#[test]
fn a_pipe_moves_alone_when_asked() {
    let (mut s, main, corner, _) = network();
    run(&mut s, "elements_move", json!({"ids": [main], "delta": [0, -1], "joined": false}));
    assert_eq!(ends(&mut s, corner), [[10.0, 0.0], [10.0, 8.0]]);
    assert!(fittings(&mut s).is_empty());
}

#[test]
fn a_moved_branch_slides_along_its_main() {
    let (mut s, main, corner, branch) = network();
    let before = fittings(&mut s);
    run(&mut s, "elements_move", json!({"ids": [branch], "delta": [1.5, 0]}));
    assert_eq!(ends(&mut s, main), [[0.0, 0.0], [10.0, 0.0]], "a branch does not drag its main");
    assert_eq!(ends(&mut s, corner), [[10.0, 0.0], [10.0, 8.0]]);
    assert_eq!(fittings(&mut s), before);
}

#[test]
fn a_riser_and_what_hangs_from_it_follow() {
    let (mut s, t) = session("d75");
    let main = pipe(&mut s, t, [0.0, 0.0], [4.0, 0.0]);
    let riser = run(
        &mut s,
        "pipe_create",
        json!({"start": [4, 0], "offset": 0.5, "end_offset": 2.5, "type": t, "system": "CW"}),
    );
    let riser = id(&riser);
    let top =
        run(&mut s, "pipe_create", json!({"start": [4, 0], "end": [4, 5], "offset": 2.5, "type": t, "system": "CW"}));
    let top = id(&top);
    let before = fittings(&mut s);
    run(&mut s, "elements_move", json!({"ids": [main], "delta": [0, 1]}));
    assert_eq!(ends(&mut s, riser), [[4.0, 1.0], [4.0, 1.0]]);
    assert_eq!(ends(&mut s, top), [[4.0, 1.0], [4.0, 5.0]]);
    assert_eq!(fittings(&mut s), before);
}

#[test]
fn pinned_pipes_stay() {
    let (mut s, main, corner, _) = network();
    run(&mut s, "elements_pin", json!({"ids": [corner], "pinned": true}));
    run(&mut s, "elements_move", json!({"ids": [main], "delta": [0, -1]}));
    assert_eq!(ends(&mut s, corner), [[10.0, 0.0], [10.0, 8.0]]);
}

#[test]
fn an_end_moved_by_either_command_takes_the_joined_pipes() {
    let (mut s, main, corner, _) = network();
    let before = fittings(&mut s);
    run(&mut s, "element_move_end", json!({"id": main, "end": "end", "point": [11, 0]}));
    assert_eq!(ends(&mut s, main), [[0.0, 0.0], [11.0, 0.0]]);
    assert_eq!(ends(&mut s, corner)[0], [11.0, 0.0]);
    assert_eq!(fittings(&mut s), before);
    run(&mut s, "element_set", json!({"id": main, "params": {"end": [10, 0]}}));
    assert_eq!(ends(&mut s, corner)[0], [10.0, 0.0]);
    assert_eq!(fittings(&mut s), before);
    run(&mut s, "element_set", json!({"id": main, "params": {"end": [9, 0]}, "joined": false}));
    assert_eq!(ends(&mut s, corner)[0], [10.0, 0.0]);
}

#[test]
fn a_pipe_follows_the_fixture_it_ends_on() {
    let (mut s, t) = session("d32");
    run(&mut s, "component_create", json!({"name": "C", "kind": "Plumbing"}));
    run(&mut s, "component_connector_add", json!({"type": "C", "direction": "left", "diameter": 0.032, "z": 0.5}));
    let c = id(&run(&mut s, "component_place", json!({"type": "C", "position": [3, 1]})));
    let at = run(&mut s, "element_get", json!({"id": c}))["params"]["position"].clone();
    assert_eq!(at, json!([3.0, 1.0]));
    let p = pipe(&mut s, t, [3.0, 1.0], [0.0, 1.0]);
    run(&mut s, "elements_move", json!({"ids": [c], "delta": [1, 0]}));
    assert_eq!(ends(&mut s, p), [[4.0, 1.0], [0.0, 1.0]]);
    run(&mut s, "elements_move", json!({"ids": [c], "delta": [0, 1]}));
    assert_eq!(ends(&mut s, p), [[4.0, 2.0], [0.0, 2.0]]);
}

#[test]
fn a_pipe_that_ends_on_the_outline_of_another_joins_it() {
    let (mut s, t) = session("d75");
    pipe(&mut s, t, [10.0, 0.0], [10.0, 8.0]);
    let p = pipe(&mut s, t, [5.0, 4.0], [9.9625, 4.0]);
    assert_eq!(ends(&mut s, p), [[5.0, 4.0], [10.0, 4.0]]);
    assert_eq!(fittings(&mut s), ["tee"]);
    // Far above it, the pipe passes over.
    let over = run(
        &mut s,
        "pipe_create",
        json!({"start": [5, 6], "end": [9.9625, 6], "offset": 1.5, "type": t, "system": "CW"}),
    );
    assert_eq!(ends(&mut s, id(&over)), [[5.0, 6.0], [9.9625, 6.0]]);
}

#[test]
fn a_branch_larger_than_the_run_is_a_tee_with_reducers() {
    let (mut s, small) = session("d32");
    let large = pipe_type(&mut s, "d50");
    pipe(&mut s, small, [0.0, 0.0], [10.0, 0.0]);
    pipe(&mut s, large, [5.0, 0.0], [5.0, 8.0]);
    let out = run(&mut s, "mep_fittings", json!({}));
    assert_eq!(out["missing"], 0, "{out}");
    let f = &out["fittings"][0];
    assert_eq!((&f["kind"], &f["status"]), (&json!("tee"), &json!("composite")), "{out}");
    let pieces: Vec<&str> = f["pieces"].as_array().unwrap().iter().map(|p| p["kind"].as_str().unwrap()).collect();
    assert_eq!(pieces, ["tee", "reducer", "reducer"]);
}

#[test]
fn what_could_not_be_connected_says_why() {
    let (mut s, t) = session("d32");
    run(&mut s, "component_create", json!({"name": "C", "kind": "Plumbing"}));
    run(&mut s, "component_connector_add", json!({"type": "C", "direction": "left", "diameter": 0.032, "z": 0.1}));
    let c = id(&run(&mut s, "component_place", json!({"type": "C", "position": [3, 1]})));
    let out = run(&mut s, "mep_connect", json!({"elements": [c]}));
    assert_eq!(out["skipped"], 1);
    let reason = &out["reasons"][0];
    assert_eq!(reason["element"], c);
    assert!(reason["code"].is_string() && !reason["message"].as_str().unwrap().is_empty(), "{out}");
    // A pipe without a system is good enough when there is no other.
    run(&mut s, "pipe_create", json!({"start": [0, 0], "end": [6, 0], "offset": 0.1, "type": t}));
    let out = run(&mut s, "mep_connect", json!({"elements": [c]}));
    assert_eq!(out["skipped"], 0, "{out}");
    assert_eq!(out["created"].as_array().unwrap().len(), 1, "{out}");
}

/// The tags of parallel pipes drawn closer than their text do not cover each other (#836).
#[test]
fn tags_of_pipes_side_by_side_do_not_overlap() {
    let (mut s, t) = session("d32");
    for k in 0..4 {
        let y = -0.15 * f64::from(k);
        pipe(&mut s, t, [0.0, y], [10.0, y]);
    }
    let v = id(&run(&mut s, "view_create", json!({"kind": "plumbing_plan", "name": "P", "scale": 200})));
    let drawing = s.drawing(cc_core::ViewId(v)).unwrap();
    let boxes: Vec<_> = drawing.tags.iter().map(|t| (t.center - t.half, t.center + t.half)).collect();
    assert_eq!(boxes.len(), 4);
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let apart = a.1.x <= b.0.x || b.1.x <= a.0.x || a.1.y <= b.0.y || b.1.y <= a.0.y;
            assert!(apart, "{boxes:?}");
        }
    }
}

/// An override the view does not know is refused, with the names it takes (#837).
#[test]
fn unknown_graphic_overrides_are_refused() {
    let mut s = Session::default();
    let w = id(&run(&mut s, "wall_create", json!({"start": [0, 0], "end": [5, 0], "height": 3})));
    let v = id(&run(&mut s, "view_create", json!({"kind": "three_d", "name": "V"})));
    let set = |overrides: Value| json!({"view": v, "ids": [w], "overrides": overrides});
    let e = s.execute("element_override_set", set(json!({"color": [255, 0, 0]}))).unwrap_err();
    assert!(e.to_string().contains("color"), "{e}");
    assert!(s.execute("element_override_set", set(json!({"projection_lines": {"color": [255, 0, 0]}}))).is_ok());
}
