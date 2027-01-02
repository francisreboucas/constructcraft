//! Saddles (issue #833): a small branch on a pipe that is drilled, not cut.

use cc_engine::Session;
use serde_json::{Value, json};

const PVC: &str = "T-PVC";

fn run(s: &mut Session, name: &str, args: Value) -> Value {
    s.execute(name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn id(v: &Value) -> u64 {
    v["id"].as_u64().unwrap()
}

/// A series of 63, 50, 32 and 25 mm with tees of 63 x 50 and 63 x 32,
/// saddles on the 63 mm with outlets of 32 mm and 3/4", and one of PE.
fn session() -> Session {
    let mut s = Session::default();
    let pipes = |sizes: &[f64]| -> Vec<Value> {
        sizes.iter().map(|d| json!({"size": format!("{d} mm"), "de": d, "e": 2, "di": d - 4.0})).collect()
    };
    let series = json!({
        "format": 1, "code": PVC, "name": "PVC", "material": "PVC", "use": "supply", "joint": "solvent",
        "stock": 6000,
        "pipes": pipes(&[63.0, 50.0, 32.0, 25.0]),
        "fittings": [
            {"kind": "tee", "size": "63 mm", "size2": "50 mm", "socket": 38, "z": 33},
            {"kind": "tee", "size": "63 mm", "size2": "32 mm", "socket": 38, "z": 33},
            {"kind": "reducer", "size": "32 mm", "size2": "25 mm", "socket": 22},
            {"kind": "saddle", "size": "63 mm", "size2": "32 mm", "width": 90, "height": 60, "socket2": 22},
            {"kind": "saddle", "size": "63 mm", "size2": "3/4\"", "width": 80, "height": 55}
        ]
    });
    run(&mut s, "pipe_series_import", json!({"text": series.to_string()}));
    let pe = json!({
        "format": 1, "code": "T-PE", "name": "PE", "material": "PE", "use": "supply", "joint": "push",
        "pipes": pipes(&[25.0]), "fittings": []
    });
    run(&mut s, "pipe_series_import", json!({"text": pe.to_string()}));
    s
}

/// A 6 m main of 63 mm with a branch of `size` of `series` in its middle.
fn branch(s: &mut Session, series: &str, size: &str) -> (u64, u64) {
    let main = id(&run(s, "pipe_type_create", json!({"series": PVC, "size": "63 mm"})));
    let small = id(&run(s, "pipe_type_create", json!({"series": series, "size": size})));
    let main = id(&run(s, "pipe_create", json!({"start": [0, 0], "end": [6, 0], "offset": 0.5, "type": main})));
    let out = id(&run(s, "pipe_create", json!({"start": [3, 0], "end": [3, 2], "offset": 0.5, "type": small})));
    (main, out)
}

fn only(s: &mut Session) -> Value {
    let out = run(s, "mep_fittings", json!({}));
    assert_eq!(out["total"], 1, "{out}");
    out["fittings"][0].clone()
}

#[test]
fn a_small_branch_takes_a_saddle_and_the_pipe_stays_whole() {
    let mut s = session();
    let (main, out) = branch(&mut s, PVC, "32 mm");
    // 32 of 63 is just over half: a tee, until the share is raised.
    assert_eq!(only(&mut s)["kind"], "tee");
    run(&mut s, "pipe_series_set", json!({"series": PVC, "saddle_percent": 55}));
    let f = only(&mut s);
    assert_eq!((&f["kind"], &f["size"], &f["size2"]), (&json!("saddle"), &json!("63 mm"), &json!("32 mm")), "{f}");
    let cut =
        |s: &mut Session, id: u64| run(s, "element_get", json!({"id": id}))["derived"]["cut_length"].as_f64().unwrap();
    assert!((cut(&mut s, main) - 6.0).abs() < 1e-9);
    assert!((cut(&mut s, out) - 1.94).abs() < 1e-9, "{}", cut(&mut s, out));
    let t = run(&mut s, "pipe_takeoff", json!({}));
    let row = t["pipes"].as_array().unwrap().iter().find(|p| p["size"] == "63 mm").unwrap().clone();
    assert_eq!(
        (&row["cuts"], &row["bars"]),
        (&json!([{"count": 1, "length": 6.0}]), &json!(1)),
        "the bar stays whole: {row}"
    );
    let fittings = t["fittings"].as_array().unwrap();
    assert_eq!(fittings.len(), 1, "{t}");
    assert_eq!((&fittings[0]["kind"], &fittings[0]["count"]), (&json!("saddle"), &json!(1)));
}

#[test]
fn each_branch_may_choose() {
    let mut s = session();
    let (_, out) = branch(&mut s, PVC, "32 mm");
    run(&mut s, "pipe_outlet_set", json!({"pipes": [out], "fitting": "saddle", "end": "end"}));
    assert_eq!(only(&mut s)["kind"], "tee", "the other end");
    run(&mut s, "pipe_outlet_set", json!({"pipes": [out], "fitting": "saddle", "end": "start"}));
    assert_eq!(only(&mut s)["kind"], "saddle");
    run(&mut s, "pipe_series_set", json!({"series": PVC, "saddle_percent": 100}));
    run(&mut s, "pipe_outlet_set", json!({"pipes": [out], "fitting": "tee"}));
    assert_eq!(only(&mut s)["kind"], "tee");
    run(&mut s, "pipe_outlet_set", json!({"pipes": [out], "fitting": "auto"}));
    assert_eq!(only(&mut s)["kind"], "saddle");
}

#[test]
fn a_reducer_or_an_adapter_follows_the_outlet() {
    let mut s = session();
    branch(&mut s, PVC, "25 mm");
    let f = only(&mut s);
    let kinds: Vec<&str> = f["pieces"].as_array().unwrap().iter().map(|p| p["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["saddle", "reducer"], "{f}");

    // A PE branch: missing without a transition, then by the thread.
    let mut s = session();
    branch(&mut s, "T-PE", "25 mm");
    assert_eq!(only(&mut s)["missing"], true);
    let sizes = json!([{"from": "3/4\"", "to": "25 mm"}]);
    run(&mut s, "pipe_transition_set", json!({"series": PVC, "to": "T-PE", "sizes": sizes}));
    let f = only(&mut s);
    let pieces: Vec<(&str, &str)> = f["pieces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["kind"].as_str().unwrap(), p["size2"].as_str().unwrap()))
        .collect();
    assert_eq!(pieces, [("saddle", "3/4\""), ("transition", "25 mm")], "{f}");
}

#[test]
fn saddles_survive_a_series_file() {
    let mut s = session();
    run(&mut s, "pipe_series_set", json!({"series": PVC, "saddle_percent": 40}));
    let series = |s: &Session| s.project().pipe_series.values().find(|x| x.code == PVC).unwrap().clone();
    let before = series(&s);
    let text = cc_core::pipe_file::write_series(&before);
    let back = cc_core::pipe_file::read_series(&text).unwrap();
    assert_eq!((&back.fittings, back.saddle_ratio), (&before.fittings, Some(0.4)));
    // A saddle needs an outlet.
    let bad = text.replace("\"size2\": \"3/4\\\"\", ", "");
    assert_ne!(bad, text);
    assert!(cc_core::pipe_file::read_series(&bad).is_err());
}
