//! Atomic creation of a rectangular wall enclosure from opposite corners.

use super::{add_element, edit};
use crate::error::{EngineError, Result};
use crate::refs::{self, Point, Ref};
use crate::{Command, CommandKind, Session, t};
use cc_core::{Category, ElementKind, LocationLine, Wall, WallTop};
use glam::DVec2;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Create four joined straight walls from two opposite corners, aligned with
/// the project X/Y axes. Dimensions refer to the selected location lines.
/// All four walls are one undo step; invalid parameters create no walls.
#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WallRectangleCreate {
    /// First corner of the rectangle, in meters.
    pub corner: Point,
    /// Opposite corner of the rectangle, in meters.
    pub opposite: Point,
    /// Base level id or name; defaults to the lowest level.
    pub level: Option<Ref>,
    /// Wall type id or name; defaults to the project's default wall type.
    #[serde(rename = "type")]
    pub type_ref: Option<Ref>,
    /// Unconnected height in meters; defaults to the project's story height.
    pub height: Option<f64>,
    /// Level to which all four wall tops are constrained.
    pub top_level: Option<Ref>,
    /// Offset above or below the top level in meters.
    pub top_offset: Option<f64>,
    /// Offset above or below the base level in meters.
    pub base_offset: Option<f64>,
    /// Centerline, CoreCenter, FinishExterior, FinishInterior, CoreExterior or CoreInterior.
    pub location_line: Option<String>,
    /// Structural intent; defaults to the wall type's setting.
    pub structural: Option<bool>,
    /// Reverse every wall's direction to swap its material-layer sides.
    #[serde(default)]
    pub flip: bool,
}

/// Return a counter-clockwise loop regardless of which opposite corner was
/// picked first. Reject non-finite or degenerate rectangles before preview or creation.
pub fn corners(corner: Point, opposite: Point) -> Result<[DVec2; 4]> {
    let first = refs::point(corner)?;
    let second = refs::point(opposite)?;
    let lower = first.min(second);
    let upper = first.max(second);
    let size = upper - lower;
    if size.x < 0.01 || size.y < 0.01 || !size.is_finite() {
        return Err(EngineError::invalid(t!("wall-rectangle-invalid")));
    }
    Ok([lower, DVec2::new(upper.x, lower.y), upper, DVec2::new(lower.x, upper.y)])
}

impl Command for WallRectangleCreate {
    const NAME: &'static str = "wall_rectangle_create";
    const KIND: CommandKind = CommandKind::Edit;

    /// Validate all shared constraints before inserting the closed wall loop atomically.
    fn run(self, session: &mut Session) -> Result<Value> {
        let vertices = corners(self.corner, self.opposite)?;
        let project = session.project();
        let level = refs::level_or_first(project, self.level.as_ref())?;
        let type_id = refs::type_of(project, Category::Wall, self.type_ref.as_ref())?;
        let wall_type = project.element_type(type_id).ok_or_else(|| EngineError::not_found("wall type"))?;
        let size = vertices[2] - vertices[0];
        if size.min_element() <= 2.0 * wall_type.thickness() {
            return Err(EngineError::invalid(t!("wall-rectangle-invalid")));
        }
        let location_line = self
            .location_line
            .map(|name| serde_json::from_value::<LocationLine>(name.into()))
            .transpose()
            .map_err(|_| EngineError::invalid("unknown wall location line"))?
            .unwrap_or_default();
        let prototype = Wall {
            height: refs::positive(self.height.unwrap_or(project.defaults().story), "height")?,
            base_offset: refs::finite(self.base_offset.unwrap_or(0.0), "base_offset")?,
            top: super::create::top(project, self.top_level.as_ref(), self.top_offset)?.unwrap_or(WallTop::Unconnected),
            location_line,
            structural: self.structural.unwrap_or_else(|| wall_type.structural_wall()),
            ..Default::default()
        };
        let created = edit(session, t!("tx-wall-rectangle"), |context| {
            let mut created = Vec::with_capacity(4);
            for index in 0..4 {
                let (start, end) = (vertices[index], vertices[(index + 1) % 4]);
                let (start, end) = if self.flip { (end, start) } else { (start, end) };
                let wall = Wall { start, end, ..prototype.clone() };
                created.push(add_element(context, level, type_id, ElementKind::Wall(wall)).0);
            }
            Ok(created)
        })?;
        Ok(json!({ "created": created }))
    }
}
