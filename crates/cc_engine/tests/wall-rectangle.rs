//! Rectangular wall enclosures: four walls from two opposite corners.

// Test helpers outside #[test] functions may fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use cc_core::{ElementId, ElementKind, Wall};
use cc_engine::{ErrorCode, Session};
use glam::DVec2;
use serde_json::{Value, json};

fn create(s: &mut Session, args: Value) -> Vec<u64> {
    let out = s.execute("wall_rectangle_create", args).unwrap_or_else(|e| panic!("wall_rectangle_create: {e:?}"));
    out["created"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap()).collect()
}

fn walls(s: &Session, ids: &[u64]) -> Vec<Wall> {
    ids.iter()
        .map(|id| match &s.project().element(ElementId(*id)).unwrap().kind {
            ElementKind::Wall(wall) => wall.clone(),
            other => panic!("{id} is not a wall: {other:?}"),
        })
        .collect()
}

#[test]
fn opposite_corners_make_a_closed_counterclockwise_loop_in_one_step() {
    let mut s = Session::default();
    let depth = s.doc.undo_depth();
    // Corners picked from the top right to the bottom left.
    let ids = create(&mut s, json!({"corner": [6.0, 4.0], "opposite": [0.0, 0.0]}));
    assert_eq!(ids.len(), 4);
    assert_eq!(s.doc.undo_depth(), depth + 1, "one undo step");
    let walls = walls(&s, &ids);
    assert_eq!(walls[0].start, DVec2::ZERO);
    assert_eq!(walls[0].end, DVec2::new(6.0, 0.0));
    for index in 0..4 {
        assert_eq!(walls[index].end, walls[(index + 1) % 4].start, "closed loop");
    }
}

#[test]
fn shared_settings_reach_every_wall_and_flip_reverses_them() {
    let mut s = Session::default();
    let ids = create(
        &mut s,
        json!({"corner": [0.0, 0.0], "opposite": [6.0, 4.0], "height": 2.5, "base_offset": 0.3, "flip": true}),
    );
    let walls = walls(&s, &ids);
    for wall in &walls {
        assert!((wall.height - 2.5).abs() < 1e-9);
        assert!((wall.base_offset - 0.3).abs() < 1e-9);
    }
    assert_eq!(walls[0].start, DVec2::new(6.0, 0.0));
    assert_eq!(walls[0].end, DVec2::ZERO);
}

#[test]
fn invalid_rectangles_create_nothing() {
    let mut s = Session::default();
    let depth = s.doc.undo_depth();
    for args in [
        json!({"corner": [0.0, 0.0], "opposite": [6.0, 0.0]}),
        json!({"corner": [0.0, 0.0], "opposite": [0.05, 4.0]}),
        json!({"corner": [0.0, 0.0], "opposite": [6.0, 4.0], "height": -1.0}),
        json!({"corner": [0.0, 0.0], "opposite": [6.0, 4.0], "location_line": "Nowhere"}),
    ] {
        let error = s.execute("wall_rectangle_create", args.clone()).map(|v| panic!("{args} gave {v}")).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidArguments, "{args}");
    }
    assert_eq!(s.doc.undo_depth(), depth);
}
