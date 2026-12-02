//! Basic architectural types authored independently of existing template types.

use super::{edit, types::type_out};
use crate::error::{EngineError, Result};
use crate::refs;
use crate::{Command, CommandKind, Ref, Session, t};
use cc_core::openings::{OpeningNames, operable_window_def};
use cc_core::{Category, ElementType, ElementTypeId, Layer, LayerFunction, TypeData, WallFunction, WindowOperation};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Create a basic wall type with one material layer. Additional layers can be
/// edited with `type_set`; existing walls and types are never changed.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WallTypeCreate {
    /// Unique wall type name.
    pub name: String,
    /// Layer thickness in meters, between 0.01 and 2.
    pub thickness: f64,
    /// Existing material name, or omitted for an unspecified material.
    pub material: Option<String>,
    /// Interior, Exterior, Foundation or Retaining; defaults to Interior.
    pub function: Option<String>,
    /// Whether new walls of this type are structural.
    #[serde(default)]
    pub structural: bool,
}

/// Validate a dimension before building a component or starting an undo transaction.
fn dimension(value: f64, low: f64, high: f64, field: &str) -> Result<f64> {
    if value.is_finite() && (low..=high).contains(&value) {
        Ok(value)
    } else {
        Err(EngineError::invalid(format!("{field} must be between {low} and {high} m")))
    }
}

/// Insert a validated type atomically, refusing ambiguous names in its category.
fn insert(s: &mut Session, name: String, category: Category, parameters: TypeData) -> Result<Value> {
    let name = name.trim().to_owned();
    if name.is_empty() || s.project().types_of(category).any(|ty| ty.name.trim() == name) {
        return Err(EngineError::invalid("type name must be nonempty and unique within its category"));
    }
    let id = edit(s, t!("arch-new-type"), |context| {
        let id = ElementTypeId(context.alloc_id());
        Ok(context.add_type(ElementType {
            id,
            name,
            data: parameters,
            info: Default::default(),
            uid: Default::default(),
        }))
    })?;
    Ok(type_out(s, id))
}

/// Resolve an optional material without silently accepting missing project materials.
fn material(s: &Session, name: Option<String>) -> Result<String> {
    name.map(|name| refs::material(s.project(), &Ref::Name(name))).transpose().map(Option::unwrap_or_default)
}

impl Command for WallTypeCreate {
    const NAME: &'static str = "wall_type_create";
    const KIND: CommandKind = CommandKind::Edit;
    /// Validate the layer and insert one independently editable wall type.
    fn run(self, s: &mut Session) -> Result<Value> {
        let thickness = dimension(self.thickness, 0.01, 2.0, "thickness")?;
        let function =
            serde_json::from_value::<WallFunction>(Value::String(self.function.unwrap_or("Interior".into())))
                .map_err(|_| EngineError::invalid("unknown wall function"))?;
        let layer = Layer {
            material: material(s, self.material)?,
            thickness,
            function: LayerFunction::Structure,
            ..Default::default()
        };
        insert(
            s,
            self.name,
            Category::Wall,
            TypeData::Wall { layers: vec![layer], function, curtain: None, structural: self.structural },
        )
    }
}

/// Create a parametric window type with an opening symbol and matching 3D panels.
/// Place instances with `window_create`; dimensions are in meters.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WindowTypeCreate {
    /// Unique window type name.
    pub name: String,
    /// Opening width, between 0.2 and 6 meters.
    pub width: f64,
    /// Opening height, between 0.2 and 6 meters.
    pub height: f64,
    /// Default sill above the wall base, between 0 and 100 meters.
    pub sill: f64,
    /// Fixed, SideHungLeft, SideHungRight, DoubleSideHung, TopHung,
    /// PivotHorizontal, PivotVertical or Sliding; defaults to Fixed.
    pub operation: Option<String>,
    /// Existing glazing material, or omitted for an unspecified material.
    pub material: Option<String>,
}

impl Command for WindowTypeCreate {
    const NAME: &'static str = "window_type_create";
    const KIND: CommandKind = CommandKind::Edit;
    /// Validate dimensions and operation before building and inserting the component.
    fn run(self, s: &mut Session) -> Result<Value> {
        let width = dimension(self.width, 0.2, 6.0, "width")?;
        let height = dimension(self.height, 0.2, 6.0, "height")?;
        let sill = dimension(self.sill, 0.0, 100.0, "sill")?;
        let operation =
            serde_json::from_value::<WindowOperation>(Value::String(self.operation.unwrap_or("Fixed".into())))
                .map_err(|_| EngineError::invalid("unknown window operation"))?;
        let names = OpeningNames::new(&|key| crate::i18n::tr(key));
        let def = operable_window_def(&names, (width, height, sill), &material(s, self.material)?, operation);
        super::types::validate(&def)?;
        let base = self.name.trim();
        let mut component = base.to_owned();
        // Definition edits propagate by component name, so a new type must own
        // a name not shared by any pre-existing parametric component.
        for suffix in 1..=s.project().types.len() + 1 {
            if !s.project().types.values().any(|ty| {
                matches!(&ty.data,
                TypeData::Component { component: existing, .. } if existing == &component)
            }) {
                break;
            }
            component = format!("{base} ({suffix})");
        }
        insert(s, self.name, Category::Window, TypeData::Component { component, def })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// New types must be independently editable and undo as a single transaction.
    #[test]
    fn wall_type_creation_is_atomic_and_undoable() {
        let mut session = Session::default();
        let count = session.project().types.len();
        let arguments = json!({"name":"Custom masonry", "thickness":0.18, "structural":true});
        let output = session.execute("wall_type_create", arguments.clone()).unwrap();
        let id = ElementTypeId(output["id"].as_u64().unwrap());
        let wall_type = session.project().element_type(id).unwrap();
        assert_eq!(wall_type.thickness(), 0.18);
        assert!(wall_type.structural_wall());
        let depth = session.doc.undo_depth();
        assert!(session.execute("wall_type_create", arguments).is_err());
        assert_eq!(session.doc.undo_depth(), depth);
        session.execute("undo", json!({})).unwrap();
        assert_eq!(session.project().types.len(), count);
        session.execute("redo", json!({})).unwrap();
        assert!(session.project().element_type(id).is_some());
    }

    /// Every supported operation must produce a valid hosted opening and 3D geometry.
    #[test]
    fn custom_windows_place_with_all_operations() {
        for operation in WindowOperation::ALL {
            let mut session = Session::default();
            let output = session
                .execute(
                    "window_type_create",
                    json!({
                        "name":"Custom window", "width":1.4, "height":1.1, "sill":0.9, "operation":operation
                    }),
                )
                .unwrap();
            let id = ElementTypeId(output["id"].as_u64().unwrap());
            let window_type = session.project().element_type(id).unwrap();
            assert_eq!(window_type.opening_size(), Some((1.4, 1.1)));
            assert_eq!(window_type.default_sill(), 0.9);
            let wall = session.execute("wall_create", json!({"start":[0,0], "end":[6,0], "height":3})).unwrap();
            session.execute("window_create", json!({"wall":wall["id"], "type":id.0, "offset":3})).unwrap();
            assert!(!session.geometry().opening_fills.is_empty());
        }
    }

    /// Invalid dimensions, references and operation names must leave the project untouched.
    #[test]
    fn invalid_type_arguments_do_not_add_undo_steps() {
        let mut session = Session::default();
        let depth = session.doc.undo_depth();
        for arguments in [
            json!({"name":"", "thickness":0.2}),
            json!({"name":"Bad", "thickness":-0.2}),
            json!({"name":"Bad", "thickness":0.2, "material":"Missing material"}),
            json!({"name":"Bad", "thickness":0.2, "function":"Unknown"}),
        ] {
            assert!(session.execute("wall_type_create", arguments).is_err());
        }
        for patch in [json!({"width":0}), json!({"height":-1}), json!({"sill":-1}), json!({"operation":"Unknown"})] {
            let mut arguments = json!({"name":"Bad", "width":1.2, "height":1.2, "sill":1});
            for (key, value) in patch.as_object().unwrap() {
                arguments[key] = value.clone();
            }
            assert!(session.execute("window_type_create", arguments).is_err());
        }
        assert_eq!(session.doc.undo_depth(), depth);
    }
}
