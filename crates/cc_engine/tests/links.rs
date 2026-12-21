//! Linked models: other projects and IFC files shown where a link places
//! them, in plans, sections and 3D, read again on reload, never picked.

// Test helpers outside #[test] functions may fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cc_engine::{ErrorCode, Session};
use serde_json::{Value, json};
use std::path::PathBuf;

fn run(s: &mut Session, name: &str, args: Value) -> Value {
    s.execute(name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn fails(s: &mut Session, name: &str, args: Value) -> ErrorCode {
    s.execute(name, args).map(|v| panic!("{name} should fail, gave {v}")).unwrap_err().code
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cc_links_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A project with one wall along X from the origin, saved at `path`.
fn save_linked(path: &PathBuf, walls: usize) {
    let mut s = Session::default();
    for i in 0..walls {
        let y = i as f64 * 3.0;
        run(&mut s, "wall_create", json!({"start": [0, y], "end": [4, y]}));
    }
    run(&mut s, "project_save", json!({"path": path}));
}

fn view_named(s: &mut Session, kind: &str) -> cc_core::ViewId {
    let views = run(s, "views_list", json!({}));
    let v = views.as_array().unwrap().iter().find(|v| v["category"] == kind).unwrap_or_else(|| panic!("no {kind}"));
    cc_core::ViewId(v["id"].as_u64().unwrap())
}

/// Lines of a view's drawing that belong to no element, inside `x` (meters
/// in a plan).
fn unowned_lines(s: &mut Session, view: cc_core::ViewId, x: (f64, f64)) -> usize {
    let d = s.drawing(view).unwrap();
    d.prims
        .iter()
        .filter(|p| match p {
            cc_views::Prim::Line { a, b, element: None, .. } => [a, b].iter().all(|q| q.x > x.0 && q.x < x.1),
            _ => false,
        })
        .count()
}

#[test]
fn linked_projects_show_where_they_are_placed() {
    let dir = temp_dir("ccad");
    let linked = dir.join("structure.ccad");
    save_linked(&linked, 1);
    let mut s = Session::default();
    run(&mut s, "project_save", json!({"path": dir.join("host.ccad")}));
    let plan = view_named(&mut s, "floor_plan");
    assert_eq!(unowned_lines(&mut s, plan, (9.5, 14.5)), 0);

    let l = run(&mut s, "link_add", json!({"path": linked, "offset": [10.0, 0.0, 0.0]}));
    assert_eq!((l["name"].as_str(), l["path"].as_str()), (Some("structure"), Some("structure.ccad")), "{l}");
    assert_eq!((l["loaded"].as_bool(), l["elements"].as_u64()), (Some(true), Some(1)), "{l}");
    // The linked wall is drawn 10 m east, belonging to no element of the host.
    let drawn = unowned_lines(&mut s, plan, (9.5, 14.5));
    assert!(drawn >= 2, "{drawn}");
    assert!(!s.geometry().linked_solids().is_empty());
    assert!(s.geometry().solids.iter().all(|x| x.element != cc_geom::link::LINKED_ELEMENT));

    // Turned a quarter about its origin, it runs north from (10, 0).
    run(&mut s, "link_set", json!({"link": "structure", "rotation": 90.0}));
    assert_eq!(unowned_lines(&mut s, plan, (11.0, 15.0)), 0);
    assert!(unowned_lines(&mut s, plan, (9.0, 11.0)) >= 2);
    // Hidden, it is not drawn; shown again, it is.
    run(&mut s, "link_set", json!({"link": "structure", "visible": false, "rotation": 0.0}));
    assert_eq!(unowned_lines(&mut s, plan, (9.5, 14.5)), 0);
    assert!(s.geometry().linked_solids().is_empty());
    run(&mut s, "link_set", json!({"link": "structure", "visible": true}));
    assert_eq!(unowned_lines(&mut s, plan, (9.5, 14.5)), drawn);

    // A section across it draws it too.
    let section = run(&mut s, "view_create", json!({"kind": "section", "start": [12, -3], "end": [12, 3], "depth": 5}));
    let section = cc_core::ViewId(section["id"].as_u64().unwrap());
    let cut = s.drawing(section).unwrap().prims.iter().filter(|p| p.element().is_none()).count();
    run(&mut s, "link_set", json!({"link": "structure", "visible": false}));
    let without = s.drawing(section).unwrap().prims.iter().filter(|p| p.element().is_none()).count();
    // The plan draws the section's mark there now, with no element either.
    let marks = unowned_lines(&mut s, plan, (9.5, 14.5));
    assert!(cut > without, "{cut} vs {without}");
    run(&mut s, "link_set", json!({"link": "structure", "visible": true}));

    // The file changes: a reload reads it again.
    save_linked(&linked, 2);
    let listed = run(&mut s, "link_reload", json!({}));
    assert_eq!(listed[0]["elements"].as_u64(), Some(2), "{listed}");

    // Names are unique; a project cannot link itself, nor a file that is not there.
    assert_eq!(fails(&mut s, "link_add", json!({"path": linked})), ErrorCode::Rejected);
    assert_eq!(
        fails(&mut s, "link_add", json!({"path": dir.join("host.ccad"), "name": "Me"})),
        ErrorCode::InvalidArguments
    );
    assert_ne!(fails(&mut s, "link_add", json!({"path": dir.join("none.ccad"), "name": "None"})), ErrorCode::Rejected);
    assert_eq!(
        fails(&mut s, "link_set", json!({"link": "structure", "offset": [f64::MAX, 0.0, 0.0]})),
        ErrorCode::InvalidArguments
    );

    // A missing file leaves the link, with why it is not shown.
    std::fs::remove_file(&linked).unwrap();
    let listed = run(&mut s, "link_reload", json!({}));
    assert_eq!(listed[0]["loaded"].as_bool(), Some(false));
    assert!(listed[0]["error"].is_string(), "{listed}");
    assert_eq!(unowned_lines(&mut s, plan, (9.5, 14.5)), marks);

    run(&mut s, "link_remove", json!({"link": "structure"}));
    assert_eq!(run(&mut s, "links_list", json!({})), json!([]));
    run(&mut s, "undo", json!({}));
    assert_eq!(run(&mut s, "links_list", json!({})).as_array().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ifc_models_link_too() {
    let dir = temp_dir("ifc");
    let mut other = Session::default();
    run(&mut other, "wall_create", json!({"start": [0, 0], "end": [4, 0]}));
    let ifc = dir.join("model.ifc");
    run(&mut other, "ifc_export", json!({"path": ifc}));
    let mut s = Session::default();
    let l = run(&mut s, "link_add", json!({"path": ifc, "name": "Architecture", "halftone": true}));
    assert_eq!(l["loaded"].as_bool(), Some(true), "{l}");
    // Unsaved, the host keeps the path as given.
    assert_eq!(l["path"].as_str(), Some(ifc.to_string_lossy().as_ref()));
    let plan = view_named(&mut s, "floor_plan");
    let d = s.drawing(plan).unwrap();
    let faint = d
        .prims
        .iter()
        .filter(|p| matches!(p, cc_views::Prim::Line { element: None, style: cc_views::LineStyle::Faint, .. }))
        .count();
    assert!(faint >= 2, "{faint}");
    let _ = std::fs::remove_dir_all(&dir);
}
