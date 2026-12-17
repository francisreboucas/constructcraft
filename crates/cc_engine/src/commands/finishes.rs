//! Room finishes catalogue, schemes and room surface assignments (see
//! [`cc_core::finish`]). Catalogue and schemes are project settings; room
//! assignments live on the room element. Every edit is one undo step.

use super::edit;
use crate::error::{EngineError, Result};
use crate::refs::{self, Ref};
use crate::registry::{Command, CommandKind};
use crate::session::Session;
use crate::t;
use cc_core::finish::{
    FinishAttribute, FinishBuildUp, FinishDef, FinishScheme, FinishUnit, FinishUsers, MAX_FINISHES, MAX_SCHEMES,
    RoomFinishes, SurfaceKind,
};
use cc_core::{BuildUpId, EditCtx, ElementId, ElementKind, FinishId, FinishSchemeId, Uid};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// Unit argument of `finish_create` and `finish_set`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnitArg {
    SquareMetre,
    Metre,
    Each,
}

impl From<UnitArg> for FinishUnit {
    fn from(u: UnitArg) -> Self {
        match u {
            UnitArg::SquareMetre => FinishUnit::SquareMetre,
            UnitArg::Metre => FinishUnit::Metre,
            UnitArg::Each => FinishUnit::Each,
        }
    }
}

/// Distinguish an omitted field (`None`) from an explicit `null` (`Some(None)`).
fn double_option<'de, D>(deserializer: D) -> std::result::Result<Option<Option<Value>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<Value>::deserialize(deserializer).map(Some)
}

fn double_option_ref<'de, D>(deserializer: D) -> std::result::Result<Option<Option<Ref>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<Ref>::deserialize(deserializer).map(Some)
}

fn unit_of(u: UnitArg) -> FinishUnit {
    u.into()
}

fn parse_surface(text: &str) -> Result<SurfaceKind> {
    SurfaceKind::parse(text)
        .ok_or_else(|| EngineError::invalid(format!("invalid_surface: '{text}' is not a valid surface kind slug")))
}

fn parse_attributes(value: &Value) -> Result<Vec<FinishAttribute>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    serde_json::from_value(value.clone()).map_err(|e| EngineError::invalid(format!("attribute_value: {e}")))
}

fn parse_build_up(value: &Value) -> Result<Option<FinishBuildUp>> {
    if value.is_null() {
        return Ok(None);
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct BuildUpInput {
        #[serde(default)]
        layers: Vec<cc_core::finish::FinishLayer>,
    }
    let input: BuildUpInput =
        serde_json::from_value(value.clone()).map_err(|e| EngineError::invalid(format!("invalid_layer: {e}")))?;
    Ok(Some(FinishBuildUp { id: BuildUpId(0), uid: Uid::default(), layers: input.layers }))
}

fn parse_surfaces(value: &Value) -> Result<BTreeMap<SurfaceKind, FinishId>> {
    serde_json::from_value(value.clone()).map_err(|e| EngineError::invalid(format!("wrong_surface: {e}")))
}

fn check_finish_code(p: &cc_core::Project, code: &str, except: Option<FinishId>) -> Result<String> {
    let code = code.trim();
    if code.is_empty() {
        return Err(EngineError::invalid("empty_code: the finish code is empty"));
    }
    if p.finish_types.values().any(|f| f.code.eq_ignore_ascii_case(code) && Some(f.id) != except) {
        return Err(EngineError::invalid(format!("duplicate_code: the finish code '{code}' is already used")));
    }
    Ok(code.to_string())
}

fn check_scheme_code(p: &cc_core::Project, code: &str, except: Option<FinishSchemeId>) -> Result<String> {
    let code = code.trim();
    if code.is_empty() {
        return Err(EngineError::invalid("empty_code: the scheme code is empty"));
    }
    if p.finish_schemes.values().any(|f| f.code.eq_ignore_ascii_case(code) && Some(f.id) != except) {
        return Err(EngineError::invalid(format!("duplicate_code: the scheme code '{code}' is already used")));
    }
    Ok(code.to_string())
}

fn resolve_material(p: &cc_core::Project, r: &Ref) -> Result<String> {
    refs::material(p, r).map_err(|e| EngineError::not_found(format!("unknown_material: {e}")))
}

/// Resolve the definition's main material and layer materials to canonical
/// project material names, refusing unknown ones.
fn canonicalize_materials(p: &cc_core::Project, def: &mut FinishDef) -> Result<()> {
    if let Some(name) = &mut def.material {
        let trimmed = name.trim().to_string();
        if trimmed.is_empty() {
            return Err(EngineError::invalid("unknown_material: the finish material name is empty"));
        }
        *name = refs::material(p, &Ref::Name(trimmed))
            .map_err(|e| EngineError::not_found(format!("unknown_material: {e}")))?;
    }
    if let Some(build) = &mut def.build_up {
        for layer in &mut build.layers {
            let trimmed = layer.material.trim().to_string();
            if trimmed.is_empty() {
                layer.material.clear();
            } else {
                layer.material = refs::material(p, &Ref::Name(trimmed))
                    .map_err(|e| EngineError::not_found(format!("unknown_material: {e}")))?;
            }
        }
    }
    Ok(())
}

fn validate_finish(p: &cc_core::Project, def: &FinishDef) -> Result<()> {
    def.validate_against(p).map_err(|m| EngineError::invalid(format!("invalid_finish: {m}")))
}

fn validate_scheme(p: &cc_core::Project, scheme: &FinishScheme) -> Result<()> {
    scheme.validate(p).map_err(|m| EngineError::invalid(format!("wrong_surface: {m}")))
}

fn register_surface(e: &mut EditCtx, surface: &SurfaceKind) {
    if !surface.is_builtin() {
        e.finish_surfaces_mut().insert(surface.clone());
    }
}

fn finish_json(def: &FinishDef) -> Result<Value> {
    serde_json::to_value(def).map_err(|e| EngineError::invalid(format!("finish serialization: {e}")))
}

fn scheme_json(p: &cc_core::Project, scheme: &FinishScheme) -> Value {
    let surfaces: serde_json::Map<String, Value> = scheme
        .surfaces
        .iter()
        .map(|(surface, id)| {
            let details = p.finish_by_id(*id).map(|f| json!({"id": id.0, "code": f.code, "name": f.name}));
            (surface.as_str().to_string(), details.unwrap_or_else(|| json!({"id": id.0})))
        })
        .collect();
    json!({
        "id": scheme.id.0,
        "uid": scheme.uid.to_string(),
        "code": scheme.code,
        "name": scheme.name,
        "surfaces": surfaces,
        "rooms": p.finish_scheme_rooms(scheme.id).len(),
    })
}

fn finish_summary(p: &cc_core::Project, def: &FinishDef) -> Value {
    let users = p.finish_users(def.id);
    json!({
        "id": def.id.0,
        "uid": def.uid.to_string(),
        "code": def.code,
        "name": def.name,
        "description": def.description,
        "surface": def.surface.as_str(),
        "unit": def.unit.code(),
        "material": def.material,
        "attributes": def.attributes.len(),
        "build_up": def.build_up.is_some(),
        "rooms": users.rooms.len(),
        "schemes": users.schemes.len(),
    })
}

fn used_by_json(p: &cc_core::Project, users: &FinishUsers) -> Value {
    let schemes: Vec<Value> = users
        .schemes
        .iter()
        .filter_map(|id| p.finish_scheme_by_id(*id))
        .map(|scheme| json!({"id": scheme.id.0, "code": scheme.code, "name": scheme.name}))
        .collect();
    json!({
        "rooms": users.rooms.iter().map(|id| id.0).collect::<Vec<_>>(),
        "schemes": schemes,
    })
}

fn room_finishes_json(p: &cc_core::Project, room: &cc_core::Room) -> Value {
    let scheme = room
        .finishes
        .scheme
        .and_then(|id| p.finish_scheme_by_id(id))
        .map(|scheme| json!({"id": scheme.id.0, "code": scheme.code, "name": scheme.name}));
    let mut surfaces = serde_json::Map::new();
    for surface in room.finishes.surfaces_used(p) {
        if let Some((id, source)) = room.finishes.resolved(p, &surface)
            && let Some(def) = p.finish_by_id(id)
        {
            surfaces.insert(
                surface.as_str().to_string(),
                json!({
                    "finish": {"id": id.0, "code": def.code, "name": def.name},
                    "source": source.code(),
                }),
            );
        }
    }
    json!({"scheme": scheme, "surfaces": Value::Object(surfaces)})
}

fn validate_rooms(p: &cc_core::Project, rooms: &[u64]) -> Result<Vec<ElementId>> {
    if rooms.is_empty() {
        return Err(EngineError::invalid("invalid_patch: no rooms given"));
    }
    let mut ids = Vec::with_capacity(rooms.len());
    let mut seen = BTreeSet::new();
    for raw in rooms {
        let id = ElementId(*raw);
        if !seen.insert(id) {
            continue;
        }
        let Some(e) = p.elements.get(&id) else {
            return Err(EngineError::not_found(format!("room {} not found", raw)));
        };
        if !matches!(e.kind, ElementKind::Room(_)) {
            return Err(EngineError::invalid(format!("element {} is not a room", raw)));
        }
        ids.push(id);
    }
    Ok(ids)
}

/// The project's finish definitions: id, code, name, description, surface,
/// unit, counts of attributes/build-ups/rooms/schemes.
#[derive(Debug, Deserialize, Serialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct FinishList {}

impl Command for FinishList {
    const NAME: &'static str = "finish_list";
    const KIND: CommandKind = CommandKind::Query;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        let mut defs: Vec<&FinishDef> = p.finish_types.values().collect();
        defs.sort_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)));
        Ok(json!({ "finishes": defs.iter().map(|d| finish_summary(p, d)).collect::<Vec<_>>() }))
    }
}

/// One finish definition in full (code, name, description, surface, unit,
/// optional project material name, attributes, build_up with its layers and
/// their project material names), plus the `used_by` rooms and schemes that
/// refer to it.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishGet {
    /// Finish id.
    pub finish: u64,
}

impl Command for FinishGet {
    const NAME: &'static str = "finish_get";
    const KIND: CommandKind = CommandKind::Query;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        let id = FinishId(self.finish);
        let def = p.finish_by_id(id).ok_or_else(|| EngineError::not_found("finish"))?;
        let mut out = finish_json(def)?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("used_by".into(), used_by_json(p, &p.finish_users(id)));
        }
        Ok(out)
    }
}

/// Create a finish definition. Required: unique non-empty `code`,
/// non-empty `name`, valid `surface` slug, and `unit`. Optional: `material`
/// (a project material name or index for the finish product), `description`,
/// typed `attributes` (`[{name, value: {type, value, unit?}, definition?,
/// source?, allowed?, min?, max?}]`), and `build_up` (`{layers: [{name,
/// role?, thickness?, material?, note?}]}`, substrate first, where each
/// layer's `material` names a project material). Returns the new `id`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishCreate {
    /// Unique finish code, e.g. `T1`.
    pub code: String,
    /// Finish name.
    pub name: String,
    /// Surface kind slug: `floor`, `wall`, `ceiling`, `base` or a custom slug.
    pub surface: String,
    pub unit: UnitArg,
    /// Optional project material name or index for the finish product.
    #[serde(default)]
    pub material: Option<Ref>,
    /// Optional description.
    #[serde(default)]
    pub description: Option<String>,
    /// Optional typed attributes.
    #[serde(default)]
    pub attributes: Option<Value>,
    /// Optional build-up layers.
    #[serde(default)]
    pub build_up: Option<Value>,
}

impl Command for FinishCreate {
    const NAME: &'static str = "finish_create";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        if p.finish_types.len() >= MAX_FINISHES {
            return Err(EngineError::rejected(format!(
                "limit_exceeded: a project has at most {MAX_FINISHES} finishes"
            )));
        }
        let code = check_finish_code(p, &self.code, None)?;
        let surface = parse_surface(&self.surface)?;
        let name = self.name.trim();
        if name.is_empty() {
            return Err(EngineError::invalid("empty_name: the finish name is empty"));
        }
        let material = match &self.material {
            Some(r) => Some(resolve_material(p, r)?),
            None => None,
        };
        let mut def = FinishDef {
            id: FinishId(0),
            uid: Uid::generate(),
            code,
            name: name.to_string(),
            description: self.description.unwrap_or_default(),
            surface: surface.clone(),
            unit: unit_of(self.unit),
            material,
            attributes: match &self.attributes {
                Some(v) => parse_attributes(v)?,
                None => Vec::new(),
            },
            build_up: match &self.build_up {
                Some(v) => parse_build_up(v)?,
                None => None,
            },
        };
        canonicalize_materials(p, &mut def)?;
        validate_finish(p, &def)?;
        let id = edit(s, t!("tx-finish-create"), |e| {
            let id = FinishId(e.alloc_id());
            let mut def = def.clone();
            def.id = id;
            if let Some(b) = &mut def.build_up {
                b.id = BuildUpId(e.alloc_id());
                b.uid = Uid::generate();
            }
            register_surface(e, &surface);
            e.finish_types_mut().insert(id, def);
            Ok(id)
        })?;
        Ok(json!({ "id": id.0 }))
    }
}

/// Change one finish definition; omitted fields stay as they are, an empty
/// string clears `description`, an empty list clears a list, and `null`
/// clears `material` or `build_up`. Changing `surface` is refused while
/// rooms or schemes use the finish. Returns the finish id.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishSet {
    /// Finish id.
    pub finish: u64,
    /// New unique code.
    #[serde(default)]
    pub code: Option<String>,
    /// New name.
    #[serde(default)]
    pub name: Option<String>,
    /// New description (`""` clears).
    #[serde(default)]
    pub description: Option<String>,
    /// New surface kind slug (refused while in use).
    #[serde(default)]
    pub surface: Option<String>,
    /// New unit.
    #[serde(default)]
    pub unit: Option<UnitArg>,
    /// New project material name or index for the finish product (`null` clears).
    #[serde(default, deserialize_with = "double_option_ref")]
    pub material: Option<Option<Ref>>,
    /// New attributes list (`[]` clears).
    #[serde(default)]
    pub attributes: Option<Value>,
    /// New build-up (`null` clears).
    #[serde(default, deserialize_with = "double_option")]
    pub build_up: Option<Option<Value>>,
}

impl Command for FinishSet {
    const NAME: &'static str = "finish_set";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let id = FinishId(self.finish);
        let p = s.project();
        let old = p.finish_by_id(id).ok_or_else(|| EngineError::not_found("finish"))?;
        let mut def = old.clone();
        if let Some(code) = &self.code {
            def.code = check_finish_code(p, code, Some(id))?;
        }
        if let Some(name) = &self.name {
            let name = name.trim();
            if name.is_empty() {
                return Err(EngineError::invalid("empty_name: the finish name is empty"));
            }
            def.name = name.to_string();
        }
        if let Some(description) = &self.description {
            def.description = description.clone();
        }
        if let Some(surface) = &self.surface {
            let next = parse_surface(surface)?;
            if next != def.surface && !p.finish_users(id).is_empty() {
                return Err(EngineError::rejected(
                    "in_use: a finish used by rooms or schemes cannot change its surface kind",
                ));
            }
            def.surface = next;
        }
        if let Some(unit) = self.unit {
            def.unit = unit_of(unit);
        }
        if let Some(slot) = &self.material {
            def.material = match slot {
                Some(r) => Some(resolve_material(p, r)?),
                None => None,
            };
        }
        if let Some(v) = &self.attributes {
            def.attributes = parse_attributes(v)?;
        }
        let build_up_given = self.build_up.as_ref().is_some_and(Option::is_some);
        if let Some(v) = &self.build_up {
            let existing = old.build_up.as_ref().map(|b| (b.id, b.uid));
            def.build_up = match v {
                Some(v) => {
                    let mut parsed = parse_build_up(v)?;
                    if let Some(b) = &mut parsed
                        && let Some((bid, buid)) = existing
                    {
                        b.id = bid;
                        b.uid = buid;
                    }
                    parsed
                }
                None => None,
            };
        }
        canonicalize_materials(p, &mut def)?;
        validate_finish(p, &def)?;
        let surface = def.surface.clone();
        let code = def.code.clone();
        let pending_build = build_up_given && def.build_up.as_ref().is_some_and(|b| b.id.0 == 0);
        edit(s, t!("tx-finish-set"), |e| {
            let dbg = def.clone();
            let mut def = dbg;
            if pending_build && let Some(b) = &mut def.build_up {
                b.id = BuildUpId(e.alloc_id());
                b.uid = Uid::generate();
            }
            register_surface(e, &surface);
            e.finish_types_mut().insert(id, def);
            Ok(())
        })?;
        Ok(json!({ "finish": id.0, "code": code }))
    }
}

/// Delete a finish definition. Refused (`in_use`) while rooms or schemes
/// use it unless `replace_with` names a finish of the same surface kind:
/// every room override/assignment and scheme entry then moves to the
/// replacement in the same undo step. Returns the deleted id and, when
/// replaced, the replacement id.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishDelete {
    /// Finish id.
    pub finish: u64,
    /// Finish id to replace it with in rooms and schemes.
    #[serde(default)]
    pub replace_with: Option<u64>,
}

impl Command for FinishDelete {
    const NAME: &'static str = "finish_delete";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let id = FinishId(self.finish);
        let p = s.project();
        let def = p.finish_by_id(id).ok_or_else(|| EngineError::not_found("finish"))?;
        let users = p.finish_users(id);
        let replacement = self.replace_with.map(FinishId);
        if !users.is_empty() {
            let Some(rep) = replacement else {
                let parts = [
                    (!users.rooms.is_empty()).then(|| format!("{} rooms", users.rooms.len())),
                    (!users.schemes.is_empty()).then(|| format!("{} schemes", users.schemes.len())),
                ];
                let names: Vec<String> = parts.into_iter().flatten().collect();
                return Err(EngineError::rejected(format!(
                    "in_use: finish {} is used by {}; give replace_with to reassign it",
                    def.code,
                    names.join(" and ")
                )));
            };
            if rep == id {
                return Err(EngineError::invalid("invalid_patch: replace_with is the finish itself"));
            }
            let Some(rd) = p.finish_by_id(rep) else {
                return Err(EngineError::not_found("replacement finish"));
            };
            if rd.surface != def.surface {
                return Err(EngineError::invalid(format!(
                    "wrong_surface: replacement {} is for surface '{}', not '{}'",
                    rd.code, rd.surface, def.surface
                )));
            }
        }
        let replacement = if users.is_empty() { None } else { replacement };
        edit(s, t!("tx-finish-delete"), |e| {
            if let Some(rep) = replacement {
                for scheme in e.finish_schemes_mut().values_mut() {
                    for finish in scheme.surfaces.values_mut() {
                        if *finish == id {
                            *finish = rep;
                        }
                    }
                }
                let room_ids: Vec<ElementId> = e.project().finish_users(id).rooms;
                for rid in room_ids {
                    if let Some(ElementKind::Room(room)) = e.element_mut(rid).map(|el| &mut el.kind) {
                        for finish in room.finishes.surfaces.values_mut() {
                            if *finish == id {
                                *finish = rep;
                            }
                        }
                    }
                }
            }
            e.finish_types_mut().remove(&id);
            Ok(())
        })?;
        Ok(match replacement {
            Some(r) => json!({"deleted": id.0, "replaced_with": r.0}),
            None => json!({"deleted": id.0}),
        })
    }
}

/// The project's finish schemes, sorted by code: id, code, name, each
/// surface's finish (id, code, name) and the number of rooms following it.
#[derive(Debug, Deserialize, Serialize, JsonSchema, Default)]
#[serde(deny_unknown_fields)]
pub struct FinishSchemeList {}

impl Command for FinishSchemeList {
    const NAME: &'static str = "finish_scheme_list";
    const KIND: CommandKind = CommandKind::Query;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        let mut schemes: Vec<&FinishScheme> = p.finish_schemes.values().collect();
        schemes.sort_by(|a, b| a.code.to_lowercase().cmp(&b.code.to_lowercase()).then(a.id.cmp(&b.id)));
        Ok(json!({ "schemes": schemes.iter().map(|scheme| scheme_json(p, scheme)).collect::<Vec<_>>() }))
    }
}

/// Create a finish scheme from `surfaces`, an object mapping surface kind
/// slugs to finish ids (e.g. `{"floor": 3, "wall": 4}`); every finish must
/// exist and match the surface kind. Returns the new scheme `id`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishSchemeCreate {
    /// Unique scheme code.
    pub code: String,
    /// Scheme name.
    pub name: String,
    /// Surface kind slug to finish id.
    pub surfaces: Value,
}

impl Command for FinishSchemeCreate {
    const NAME: &'static str = "finish_scheme_create";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        if p.finish_schemes.len() >= MAX_SCHEMES {
            return Err(EngineError::rejected(format!("limit_exceeded: a project has at most {MAX_SCHEMES} schemes")));
        }
        let code = check_scheme_code(p, &self.code, None)?;
        let name = self.name.trim();
        if name.is_empty() {
            return Err(EngineError::invalid("empty_name: the scheme name is empty"));
        }
        let surfaces = parse_surfaces(&self.surfaces)?;
        let scheme =
            FinishScheme { id: FinishSchemeId(0), uid: Uid::generate(), code, name: name.to_string(), surfaces };
        validate_scheme(p, &scheme)?;
        let pkgs_surfaces: Vec<SurfaceKind> = scheme.surfaces.keys().cloned().collect();
        let id = edit(s, t!("tx-finish-scheme-create"), |e| {
            let id = FinishSchemeId(e.alloc_id());
            let mut scheme = scheme.clone();
            scheme.id = id;
            for surface in &pkgs_surfaces {
                register_surface(e, surface);
            }
            e.finish_schemes_mut().insert(id, scheme);
            Ok(id)
        })?;
        Ok(json!({ "id": id.0 }))
    }
}

/// Change one finish scheme: omitted fields stay, `surfaces` replaces the
/// whole mapping and must stay non-empty and valid (finish exists, surface
/// matches). Returns the scheme id.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishSchemeSet {
    /// Scheme id.
    pub scheme: u64,
    /// New unique scheme code.
    #[serde(default)]
    pub code: Option<String>,
    /// New scheme name.
    #[serde(default)]
    pub name: Option<String>,
    /// New surface kind slug to finish id mapping.
    #[serde(default)]
    pub surfaces: Option<Value>,
}

impl Command for FinishSchemeSet {
    const NAME: &'static str = "finish_scheme_set";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let id = FinishSchemeId(self.scheme);
        let p = s.project();
        let old = p.finish_scheme_by_id(id).ok_or_else(|| EngineError::not_found("finish scheme"))?;
        let mut scheme = old.clone();
        if let Some(code) = &self.code {
            scheme.code = check_scheme_code(p, code, Some(id))?;
        }
        if let Some(name) = &self.name {
            let name = name.trim();
            if name.is_empty() {
                return Err(EngineError::invalid("empty_name: the scheme name is empty"));
            }
            scheme.name = name.to_string();
        }
        if let Some(v) = &self.surfaces {
            scheme.surfaces = parse_surfaces(v)?;
        }
        validate_scheme(p, &scheme)?;
        let surfaces: Vec<SurfaceKind> = scheme.surfaces.keys().cloned().collect();
        edit(s, t!("tx-finish-scheme-set"), |e| {
            for surface in &surfaces {
                register_surface(e, surface);
            }
            e.finish_schemes_mut().insert(id, scheme.clone());
            Ok(())
        })?;
        Ok(json!({ "scheme": id.0 }))
    }
}

/// Delete a finish scheme. Rooms that follow it keep their finishes as
/// individual assignments (existing overrides win): the scheme's surfaces
/// are materialised into each room before the scheme goes. Returns the
/// deleted id and the rooms changed.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FinishSchemeDelete {
    /// Scheme id.
    pub scheme: u64,
}

impl Command for FinishSchemeDelete {
    const NAME: &'static str = "finish_scheme_delete";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let id = FinishSchemeId(self.scheme);
        let p = s.project();
        let scheme = p.finish_scheme_by_id(id).ok_or_else(|| EngineError::not_found("finish scheme"))?.clone();
        let rooms = p.finish_scheme_rooms(id);
        edit(s, t!("tx-finish-scheme-delete"), |e| {
            for rid in &rooms {
                if let Some(ElementKind::Room(room)) = e.element_mut(*rid).map(|el| &mut el.kind)
                    && room.finishes.scheme == Some(id)
                {
                    {
                        let existing = std::mem::take(&mut room.finishes.surfaces);
                        let mut surfaces = BTreeMap::new();
                        for (surface, finish) in &scheme.surfaces {
                            if let Some(own) = existing.get(surface) {
                                surfaces.insert(surface.clone(), *own);
                            } else {
                                surfaces.insert(surface.clone(), *finish);
                            }
                        }
                        for (surface, finish) in existing {
                            surfaces.entry(surface).or_insert(finish);
                        }
                        room.finishes.surfaces = surfaces;
                        room.finishes.scheme = None;
                    }
                }
            }
            e.finish_schemes_mut().remove(&id);
            Ok(())
        })?;
        Ok(json!({
            "deleted": id.0,
            "detached": rooms.iter().map(|r| r.0).collect::<Vec<_>>(),
        }))
    }
}

/// Assign finishes to rooms in one undo step. Give either `finish` with
/// `surface` (sets that surface; when the room follows a scheme this
/// creates an override for that surface only) or `scheme` (the room
/// follows the scheme; fills its surfaces and clears all overrides).
/// Every id must be an existing room element.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomFinishSet {
    /// Room element ids.
    pub rooms: Vec<u64>,
    /// Surface kind slug (required with `finish`, omitted with `scheme`).
    #[serde(default)]
    pub surface: Option<String>,
    /// Finish id to assign.
    #[serde(default)]
    pub finish: Option<u64>,
    /// Scheme id to apply.
    #[serde(default)]
    pub scheme: Option<u64>,
}

impl Command for RoomFinishSet {
    const NAME: &'static str = "room_finish_set";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let room_ids = validate_rooms(s.project(), &self.rooms)?;
        match (self.finish, self.scheme) {
            (Some(fid), None) => {
                let surface_text = self
                    .surface
                    .as_deref()
                    .ok_or_else(|| EngineError::invalid("invalid_patch: surface is required with finish"))?;
                let surface = parse_surface(surface_text)?;
                let finish = FinishId(fid);
                let p = s.project();
                let def = p.finish_by_id(finish).ok_or_else(|| EngineError::not_found("finish"))?;
                if def.surface != surface {
                    return Err(EngineError::invalid(format!(
                        "wrong_surface: finish {} is for surface '{}', not '{}'",
                        def.code, def.surface, surface
                    )));
                }
                edit(s, t!("tx-room-finish-set"), |e| {
                    register_surface(e, &surface);
                    for rid in &room_ids {
                        if let Some(ElementKind::Room(room)) = e.element_mut(*rid).map(|el| &mut el.kind) {
                            room.finishes.surfaces.insert(surface.clone(), finish);
                        }
                    }
                    Ok(())
                })?;
            }
            (None, Some(pid)) => {
                if self.surface.is_some() {
                    return Err(EngineError::invalid("invalid_patch: surface is not used with scheme"));
                }
                let scheme = FinishSchemeId(pid);
                let p = s.project();
                if p.finish_scheme_by_id(scheme).is_none() {
                    return Err(EngineError::not_found("finish scheme"));
                }
                let surfaces: Vec<SurfaceKind> = p
                    .finish_scheme_by_id(scheme)
                    .map(|scheme| scheme.surfaces.keys().cloned().collect())
                    .unwrap_or_default();
                edit(s, t!("tx-room-finish-set"), |e| {
                    for surface in &surfaces {
                        register_surface(e, surface);
                    }
                    for rid in &room_ids {
                        if let Some(ElementKind::Room(room)) = e.element_mut(*rid).map(|el| &mut el.kind) {
                            room.finishes.scheme = Some(scheme);
                            room.finishes.surfaces.clear();
                        }
                    }
                    Ok(())
                })?;
            }
            _ => return Err(EngineError::invalid("invalid_patch: give exactly one of finish or scheme")),
        }
        Ok(json!({ "rooms": room_ids.iter().map(|id| id.0).collect::<Vec<_>>() }))
    }
}

/// Clear finish assignments from rooms in one undo step. With `surface`,
/// removes that surface's override or assignment: a room following a
/// scheme then shows the scheme's value again (or Not set when the
/// scheme has none). Without `surface`, clears the room's scheme and all
/// surface assignments.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomFinishClear {
    /// Room element ids.
    pub rooms: Vec<u64>,
    /// Surface kind slug to clear (omitted: clear the whole finishes layer).
    #[serde(default)]
    pub surface: Option<String>,
}

impl Command for RoomFinishClear {
    const NAME: &'static str = "room_finish_clear";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let room_ids = validate_rooms(s.project(), &self.rooms)?;
        let surface = match &self.surface {
            Some(text) => Some(parse_surface(text)?),
            None => None,
        };
        edit(s, t!("tx-room-finish-clear"), |e| {
            for rid in &room_ids {
                if let Some(ElementKind::Room(room)) = e.element_mut(*rid).map(|el| &mut el.kind) {
                    match &surface {
                        Some(surface) => {
                            room.finishes.surfaces.remove(surface);
                        }
                        None => room.finishes = RoomFinishes::default(),
                    }
                }
            }
            Ok(())
        })?;
        Ok(json!({ "rooms": room_ids.iter().map(|id| id.0).collect::<Vec<_>>() }))
    }
}

/// JSON for a room's finishes as `element_get` derives them.
pub(crate) fn derived_room_finishes(p: &cc_core::Project, room: &cc_core::Room) -> Value {
    room_finishes_json(p, room)
}
