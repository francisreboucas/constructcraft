//! Room finishes catalogue: finish definitions with typed attributes and an
//! optional build-up, packages, and the per-room surface assignments.
//!
//! Finish definitions and packages live in the project settings; assignments
//! live on [`Room`](crate::Room) so copies, phases and deletion follow the
//! room. Nothing here creates geometry or changes room boundaries.

use crate::{ElementId, ElementKind, Project, Room, Uid};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub use crate::ids::{BuildUpId, FinishId, FinishPackageId};

/// Most finish definitions in a project.
pub const MAX_FINISHES: usize = 500;
/// Most finish packages in a project.
pub const MAX_PACKAGES: usize = 200;
/// Most attributes on one finish.
pub const MAX_ATTRIBUTES: usize = 100;
/// Most layers in one build-up.
pub const MAX_LAYERS: usize = 50;
/// Most classifications of one finish.
pub const MAX_CLASSIFICATIONS: usize = 20;
/// Most external identifiers of one finish.
pub const MAX_EXTERNAL_IDS: usize = 20;
/// Longest surface slug, in characters.
pub const MAX_SURFACE_LEN: usize = 32;
/// Longest code, name, attribute name or short text, in characters.
pub const MAX_TEXT: usize = 200;
/// Longest description, note or source, in characters.
pub const MAX_DESCRIPTION: usize = 1000;
/// Largest layer thickness, metres.
pub const MAX_LAYER_THICKNESS: f64 = 1.0;

/// An open surface kind slug (`floor`, `wall`, `ceiling`, `base` or a
/// project-defined kind such as `worktop`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SurfaceKind(String);

impl SurfaceKind {
    pub const FLOOR: &'static str = "floor";
    pub const WALL: &'static str = "wall";
    pub const CEILING: &'static str = "ceiling";
    pub const BASE: &'static str = "base";
    /// The built-in surface kinds, in the order the interface lists them.
    pub const BUILTIN: [&'static str; 4] = [Self::FLOOR, Self::WALL, Self::CEILING, Self::BASE];

    /// Parse and validate a surface kind slug.
    pub fn parse(text: &str) -> Option<Self> {
        let slug = text.trim();
        if !valid_surface_slug(slug) {
            return None;
        }
        Some(Self(slug.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn floor() -> Self {
        Self(Self::FLOOR.to_string())
    }

    pub fn wall() -> Self {
        Self(Self::WALL.to_string())
    }

    pub fn ceiling() -> Self {
        Self(Self::CEILING.to_string())
    }

    pub fn base() -> Self {
        Self(Self::BASE.to_string())
    }

    /// Whether this is one of the four built-in surface kinds.
    pub fn is_builtin(&self) -> bool {
        Self::BUILTIN.contains(&self.0.as_str())
    }
}

impl fmt::Display for SurfaceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn valid_surface_slug(slug: &str) -> bool {
    let mut chars = slug.chars();
    let Some(first) = chars.next() else { return false };
    if !first.is_ascii_lowercase() || slug.chars().count() > MAX_SURFACE_LEN {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

/// Unit of a finish's measured quantity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishUnit {
    SquareMetre,
    Metre,
    Each,
}

impl FinishUnit {
    pub const ALL: [FinishUnit; 3] = [Self::SquareMetre, Self::Metre, Self::Each];

    pub fn code(self) -> &'static str {
        match self {
            Self::SquareMetre => "square_metre",
            Self::Metre => "metre",
            Self::Each => "each",
        }
    }
}

/// A typed attribute value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FinishValue {
    Text {
        value: String,
    },
    Number {
        value: f64,
        #[serde(default)]
        unit: String,
    },
    Bool {
        value: bool,
    },
    Choice {
        value: String,
    },
}

/// One typed attribute of a finish definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinishAttribute {
    pub name: String,
    pub definition: String,
    pub source: String,
    pub value: FinishValue,
    pub allowed: Vec<String>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Default for FinishAttribute {
    fn default() -> Self {
        Self {
            name: String::new(),
            definition: String::new(),
            source: String::new(),
            value: FinishValue::Text { value: String::new() },
            allowed: Vec::new(),
            min: None,
            max: None,
        }
    }
}

impl FinishAttribute {
    /// Check the attribute's fields and its value against its declared type,
    /// allowed values and bounds.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("the attribute name is empty".into());
        }
        if self.name.chars().count() > MAX_TEXT {
            return Err(format!("the attribute name is longer than {MAX_TEXT} characters"));
        }
        if self.definition.chars().count() > MAX_DESCRIPTION {
            return Err(format!("the attribute definition is longer than {MAX_DESCRIPTION} characters"));
        }
        if self.source.chars().count() > MAX_DESCRIPTION {
            return Err(format!("the attribute source is longer than {MAX_DESCRIPTION} characters"));
        }
        match &self.value {
            FinishValue::Text { value } => {
                if value.chars().count() > MAX_DESCRIPTION {
                    return Err(format!("the attribute value is longer than {MAX_DESCRIPTION} characters"));
                }
                if !self.allowed.is_empty() || self.min.is_some() || self.max.is_some() {
                    return Err("text attributes take no allowed values or range".into());
                }
            }
            FinishValue::Bool { .. } => {
                if !self.allowed.is_empty() || self.min.is_some() || self.max.is_some() {
                    return Err("boolean attributes take no allowed values or range".into());
                }
            }
            FinishValue::Number { value, unit } => {
                if !value.is_finite() {
                    return Err("the attribute number is not finite".into());
                }
                if unit.chars().count() > 32 {
                    return Err("the attribute unit is too long".into());
                }
                if !self.allowed.is_empty() {
                    return Err("number attributes take no allowed values".into());
                }
                if self.min.is_some_and(|v| !v.is_finite()) || self.max.is_some_and(|v| !v.is_finite()) {
                    return Err("the attribute range is not finite".into());
                }
                if let (Some(min), Some(max)) = (self.min, self.max)
                    && min > max
                {
                    return Err("the attribute minimum is greater than its maximum".into());
                }
                if self.min.is_some_and(|min| *value < min) || self.max.is_some_and(|max| *value > max) {
                    return Err("the attribute value is outside its range".into());
                }
            }
            FinishValue::Choice { value } => {
                if self.allowed.is_empty() {
                    return Err("choice attributes need allowed values".into());
                }
                if self.allowed.iter().any(|a| a.trim().is_empty() || a.chars().count() > MAX_TEXT) {
                    return Err("a choice allowed value is empty or too long".into());
                }
                if self.min.is_some() || self.max.is_some() {
                    return Err("choice attributes take no range".into());
                }
                if !self.allowed.iter().any(|a| a == value) {
                    return Err(format!("the value '{value}' is not one of the allowed choices"));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self) -> usize {
        let mut repairs = 0;
        let trimmed = self.name.trim().to_string();
        let changed = trimmed != self.name;
        self.name = trimmed;
        repairs += usize::from(changed);
        repairs += truncate_text(&mut self.definition, MAX_DESCRIPTION);
        repairs += truncate_text(&mut self.source, MAX_DESCRIPTION);
        let before = self.allowed.len();
        self.allowed.retain(|a| !a.trim().is_empty() && a.chars().count() <= MAX_TEXT);
        repairs += before - self.allowed.len();
        self.allowed.truncate(MAX_ATTRIBUTES);
        if let FinishValue::Text { value } = &mut self.value {
            repairs += truncate_text(value, MAX_DESCRIPTION);
        }
        if let FinishValue::Number { unit, .. } = &mut self.value {
            repairs += truncate_text(unit, 32);
        }
        if self.validate().is_err() {
            match &mut self.value {
                FinishValue::Number { value, .. } => {
                    if !value.is_finite() {
                        *value = 0.0;
                        repairs += 1;
                    }
                    let lo = self.min.filter(|v| v.is_finite());
                    let hi = self.max.filter(|v| v.is_finite());
                    self.min = lo;
                    self.max = hi;
                    if let (Some(a), Some(b)) = (self.min, self.max)
                        && a > b
                    {
                        self.max = Some(a);
                        repairs += 1;
                    }
                    if let Some(lo) = self.min
                        && *value < lo
                    {
                        *value = lo;
                        repairs += 1;
                    }
                    if let Some(hi) = self.max
                        && *value > hi
                    {
                        *value = hi;
                        repairs += 1;
                    }
                }
                FinishValue::Choice { value }
                    if !self.allowed.is_empty()
                        && !self.allowed.iter().any(|a| a == value)
                        && let Some(first) = self.allowed.first() =>
                {
                    *value = first.clone();
                    repairs += 1;
                }
                _ => {}
            }
        }
        repairs
    }
}

/// Role of a layer in a finish build-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishLayerRole {
    Substrate,
    Levelling,
    Screed,
    Waterproofing,
    Insulation,
    Adhesive,
    Board,
    Plaster,
    Finish,
    Paint,
    Sealant,
    Frame,
    #[default]
    Other,
}

impl FinishLayerRole {
    pub const ALL: [FinishLayerRole; 13] = [
        Self::Substrate,
        Self::Levelling,
        Self::Screed,
        Self::Waterproofing,
        Self::Insulation,
        Self::Adhesive,
        Self::Board,
        Self::Plaster,
        Self::Finish,
        Self::Paint,
        Self::Sealant,
        Self::Frame,
        Self::Other,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Substrate => "substrate",
            Self::Levelling => "levelling",
            Self::Screed => "screed",
            Self::Waterproofing => "waterproofing",
            Self::Insulation => "insulation",
            Self::Adhesive => "adhesive",
            Self::Board => "board",
            Self::Plaster => "plaster",
            Self::Finish => "finish",
            Self::Paint => "paint",
            Self::Sealant => "sealant",
            Self::Frame => "frame",
            Self::Other => "other",
        }
    }
}

/// A product or library reference (no prices).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryRef {
    pub library: String,
    pub key: String,
    #[serde(default)]
    pub url: String,
}

impl LibraryRef {
    pub fn validate(&self) -> Result<(), String> {
        for (label, text) in [("library", &self.library), ("key", &self.key)] {
            if text.trim().is_empty() {
                return Err(format!("the library reference {label} is empty"));
            }
            if text.chars().count() > MAX_TEXT {
                return Err(format!("the library reference {label} is longer than {MAX_TEXT} characters"));
            }
        }
        validate_url(&self.url)
    }

    pub(crate) fn repair(&mut self) -> usize {
        let mut repairs = 0;
        repairs += trim_text(&mut self.library);
        repairs += trim_text(&mut self.key);
        repairs += trim_text(&mut self.url);
        repairs += truncate_text(&mut self.library, MAX_TEXT);
        repairs += truncate_text(&mut self.key, MAX_TEXT);
        repairs += truncate_text(&mut self.url, MAX_DESCRIPTION);
        if validate_url(&self.url).is_err() {
            self.url.clear();
            repairs += 1;
        }
        repairs
    }
}

fn validate_url(url: &str) -> Result<(), String> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(());
    }
    if url.chars().count() > MAX_DESCRIPTION {
        return Err(format!("the url is longer than {MAX_DESCRIPTION} characters"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the url contains whitespace or control characters".into());
    }
    if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("urn:")) {
        return Err("the url must start with http://, https:// or urn:".into());
    }
    Ok(())
}

/// One material layer of a finish build-up, substrate first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FinishLayer {
    pub name: String,
    pub role: FinishLayerRole,
    pub thickness: Option<f64>,
    pub material: String,
    pub product_ref: Option<LibraryRef>,
    pub note: String,
}

impl FinishLayer {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("the layer name is empty".into());
        }
        if self.name.chars().count() > MAX_TEXT {
            return Err(format!("the layer name is longer than {MAX_TEXT} characters"));
        }
        if self.material.chars().count() > MAX_TEXT {
            return Err(format!("the layer material is longer than {MAX_TEXT} characters"));
        }
        if self.note.chars().count() > MAX_DESCRIPTION {
            return Err(format!("the layer note is longer than {MAX_DESCRIPTION} characters"));
        }
        if let Some(t) = self.thickness
            && !(t.is_finite() && t > 0.0 && t <= MAX_LAYER_THICKNESS)
        {
            return Err(format!("the layer thickness must be greater than 0 and at most {MAX_LAYER_THICKNESS} m"));
        }
        if let Some(r) = &self.product_ref {
            r.validate()?;
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self) -> usize {
        let mut repairs = 0;
        repairs += trim_text(&mut self.name);
        repairs += trim_text(&mut self.material);
        repairs += truncate_text(&mut self.name, MAX_TEXT);
        repairs += truncate_text(&mut self.material, MAX_TEXT);
        repairs += truncate_text(&mut self.note, MAX_DESCRIPTION);
        if let Some(t) = self.thickness
            && !(t.is_finite() && t > 0.0 && t <= MAX_LAYER_THICKNESS)
        {
            self.thickness = if t.is_finite() && t > MAX_LAYER_THICKNESS { Some(MAX_LAYER_THICKNESS) } else { None };
            repairs += 1;
        }
        if let Some(r) = &mut self.product_ref {
            repairs += r.repair();
            if r.library.trim().is_empty() || r.key.trim().is_empty() {
                self.product_ref = None;
                repairs += 1;
            }
        }
        repairs
    }
}

/// A finish's embedded build-up: ordered layers, substrate first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishBuildUp {
    pub id: BuildUpId,
    #[serde(default)]
    pub uid: Uid,
    #[serde(default)]
    pub layers: Vec<FinishLayer>,
}

impl FinishBuildUp {
    pub fn validate(&self) -> Result<(), String> {
        if self.layers.is_empty() {
            return Err("a build-up needs at least one layer".into());
        }
        if self.layers.len() > MAX_LAYERS {
            return Err(format!("a build-up has at most {MAX_LAYERS} layers"));
        }
        for layer in &self.layers {
            layer.validate()?;
        }
        Ok(())
    }
}

/// A classification code from a classification system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Classification {
    pub system: String,
    pub code: String,
}

impl Classification {
    pub fn validate(&self) -> Result<(), String> {
        for (label, text) in [("system", &self.system), ("code", &self.code)] {
            if text.trim().is_empty() {
                return Err(format!("the classification {label} is empty"));
            }
            if text.chars().count() > MAX_TEXT {
                return Err(format!("the classification {label} is longer than {MAX_TEXT} characters"));
            }
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self) -> usize {
        trim_text(&mut self.system)
            + trim_text(&mut self.code)
            + truncate_text(&mut self.system, MAX_TEXT)
            + truncate_text(&mut self.code, MAX_TEXT)
    }
}

/// An external identifier (data dictionary or library key).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalId {
    pub system: String,
    pub key: String,
}

impl ExternalId {
    pub fn validate(&self) -> Result<(), String> {
        for (label, text) in [("system", &self.system), ("key", &self.key)] {
            if text.trim().is_empty() {
                return Err(format!("the external identifier {label} is empty"));
            }
            if text.chars().count() > MAX_TEXT {
                return Err(format!("the external identifier {label} is longer than {MAX_TEXT} characters"));
            }
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self) -> usize {
        trim_text(&mut self.system)
            + trim_text(&mut self.key)
            + truncate_text(&mut self.system, MAX_TEXT)
            + truncate_text(&mut self.key, MAX_TEXT)
    }
}

/// A finish definition of the project catalogue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishDef {
    pub id: FinishId,
    #[serde(default)]
    pub uid: Uid,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub surface: SurfaceKind,
    pub unit: FinishUnit,
    #[serde(default)]
    pub classifications: Vec<Classification>,
    #[serde(default)]
    pub external_ids: Vec<ExternalId>,
    #[serde(default)]
    pub product_ref: Option<LibraryRef>,
    #[serde(default)]
    pub attributes: Vec<FinishAttribute>,
    #[serde(default)]
    pub build_up: Option<FinishBuildUp>,
}

impl FinishDef {
    /// Validate the definition's own fields (not uniqueness or references).
    pub fn validate(&self) -> Result<(), String> {
        if surface_slug_invalid(&self.surface) {
            return Err(format!("the surface kind '{}' is not a valid slug", self.surface));
        }
        if self.code.trim().is_empty() {
            return Err("the finish code is empty".into());
        }
        if self.code.chars().count() > MAX_TEXT {
            return Err(format!("the finish code is longer than {MAX_TEXT} characters"));
        }
        if self.name.trim().is_empty() {
            return Err("the finish name is empty".into());
        }
        if self.name.chars().count() > MAX_TEXT {
            return Err(format!("the finish name is longer than {MAX_TEXT} characters"));
        }
        if self.description.chars().count() > MAX_DESCRIPTION {
            return Err(format!("the finish description is longer than {MAX_DESCRIPTION} characters"));
        }
        if self.classifications.len() > MAX_CLASSIFICATIONS {
            return Err(format!("a finish has at most {MAX_CLASSIFICATIONS} classifications"));
        }
        for c in &self.classifications {
            c.validate()?;
        }
        if self.external_ids.len() > MAX_EXTERNAL_IDS {
            return Err(format!("a finish has at most {MAX_EXTERNAL_IDS} external identifiers"));
        }
        for x in &self.external_ids {
            x.validate()?;
        }
        if let Some(r) = &self.product_ref {
            r.validate()?;
        }
        if self.attributes.len() > MAX_ATTRIBUTES {
            return Err(format!("a finish has at most {MAX_ATTRIBUTES} attributes"));
        }
        let mut names = BTreeSet::new();
        for a in &self.attributes {
            a.validate()?;
            let key = a.name.trim().to_lowercase();
            if !names.insert(key) {
                return Err(format!("the attribute name '{}' is repeated", a.name.trim()));
            }
        }
        if let Some(b) = &self.build_up {
            b.validate()?;
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self) -> usize {
        let mut repairs = 0;
        if self.uid.is_nil() {
            self.uid = Uid::generate();
            repairs += 1;
        }
        repairs += trim_text(&mut self.code);
        repairs += trim_text(&mut self.name);
        repairs += truncate_text(&mut self.code, MAX_TEXT);
        repairs += truncate_text(&mut self.name, MAX_TEXT);
        repairs += truncate_text(&mut self.description, MAX_DESCRIPTION);
        let before = self.classifications.len();
        self.classifications.retain(|c| c.validate().is_ok());
        self.classifications.truncate(MAX_CLASSIFICATIONS);
        repairs += before - self.classifications.len();
        for c in &mut self.classifications {
            repairs += c.repair();
        }
        let before = self.external_ids.len();
        self.external_ids.retain(|x| x.validate().is_ok());
        self.external_ids.truncate(MAX_EXTERNAL_IDS);
        repairs += before - self.external_ids.len();
        for x in &mut self.external_ids {
            repairs += x.repair();
        }
        if let Some(r) = &mut self.product_ref {
            repairs += r.repair();
            if r.library.trim().is_empty() || r.key.trim().is_empty() {
                self.product_ref = None;
                repairs += 1;
            }
        }
        let before = self.attributes.len();
        self.attributes.truncate(MAX_ATTRIBUTES);
        repairs += before - self.attributes.len();
        for a in &mut self.attributes {
            repairs += a.repair();
        }
        let mut seen = BTreeSet::new();
        let before = self.attributes.len();
        self.attributes.retain(|a| !a.name.trim().is_empty() && seen.insert(a.name.trim().to_lowercase()));
        repairs += before - self.attributes.len();
        if let Some(b) = &mut self.build_up {
            let before = b.layers.len();
            b.layers.truncate(MAX_LAYERS);
            repairs += before - b.layers.len();
            for layer in &mut b.layers {
                repairs += layer.repair();
            }
            let before = b.layers.len();
            b.layers.retain(|l| !l.name.trim().is_empty());
            repairs += before - b.layers.len();
            if b.layers.is_empty() {
                self.build_up = None;
                repairs += 1;
            }
        }
        repairs
    }
}

/// A finish package: named finishes per surface kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishPackage {
    pub id: FinishPackageId,
    #[serde(default)]
    pub uid: Uid,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub surfaces: BTreeMap<SurfaceKind, FinishId>,
}

impl FinishPackage {
    /// Validate own fields and entries against the project's finishes.
    pub fn validate(&self, project: &Project) -> Result<(), String> {
        self.validate_against(&project.finish_types)
    }

    fn validate_against(&self, finishes: &BTreeMap<FinishId, FinishDef>) -> Result<(), String> {
        if self.code.trim().is_empty() {
            return Err("the package code is empty".into());
        }
        if self.code.chars().count() > MAX_TEXT {
            return Err(format!("the package code is longer than {MAX_TEXT} characters"));
        }
        if self.name.trim().is_empty() {
            return Err("the package name is empty".into());
        }
        if self.name.chars().count() > MAX_TEXT {
            return Err(format!("the package name is longer than {MAX_TEXT} characters"));
        }
        if self.surfaces.is_empty() {
            return Err("a package needs at least one surface".into());
        }
        for (surface, finish) in &self.surfaces {
            if surface_slug_invalid(surface) {
                return Err(format!("the surface kind '{surface}' is not a valid slug"));
            }
            let Some(def) = finishes.get(finish) else {
                return Err(format!("the package refers to the missing finish {}", finish.0));
            };
            if def.surface != *surface {
                return Err(format!("the finish '{}' is for surface '{}', not '{}'", def.code, def.surface, surface));
            }
        }
        Ok(())
    }

    pub(crate) fn repair(&mut self, finishes: &BTreeMap<FinishId, FinishDef>) -> usize {
        let mut repairs = 0;
        if self.uid.is_nil() {
            self.uid = Uid::generate();
            repairs += 1;
        }
        repairs += trim_text(&mut self.code);
        repairs += trim_text(&mut self.name);
        repairs += truncate_text(&mut self.code, MAX_TEXT);
        repairs += truncate_text(&mut self.name, MAX_TEXT);
        let before = self.surfaces.len();
        self.surfaces.retain(|surface, finish| {
            surface_slug_ok(surface) && finishes.get(finish).is_some_and(|d| d.surface == *surface)
        });
        repairs += before - self.surfaces.len();
        repairs
    }
}

/// One room's finish assignments: an optional package the room follows and
/// per-surface overrides (or direct assignments when no package is set).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RoomFinishes {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<FinishPackageId>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub surfaces: BTreeMap<SurfaceKind, FinishId>,
}

impl RoomFinishes {
    pub fn is_empty(&self) -> bool {
        self.package.is_none() && self.surfaces.is_empty()
    }

    /// The finish resolved for `surface`, and where it comes from.
    pub fn resolved(&self, project: &Project, surface: &SurfaceKind) -> Option<(FinishId, FinishSource)> {
        if let Some(f) = self.surfaces.get(surface) {
            let source = if self.package.is_some() { FinishSource::Override } else { FinishSource::Assigned };
            if project.finish_by_id(*f).is_some() {
                return Some((*f, source));
            }
        }
        let package = self.package.and_then(|p| project.finish_package_by_id(p))?;
        let finish = *package.surfaces.get(surface)?;
        project.finish_by_id(finish).is_some().then_some((finish, FinishSource::Package))
    }

    /// Every surface kind this room has an answer for: package surfaces plus
    /// direct assignments/overrides.
    pub fn surfaces_used(&self, project: &Project) -> BTreeSet<SurfaceKind> {
        let mut out: BTreeSet<SurfaceKind> = self.surfaces.keys().cloned().collect();
        if let Some(package) = self.package.and_then(|p| project.finish_package_by_id(p)) {
            out.extend(package.surfaces.keys().cloned());
        }
        out
    }

    pub(crate) fn repair(
        &mut self,
        finishes: &BTreeMap<FinishId, FinishDef>,
        packages: &BTreeMap<FinishPackageId, FinishPackage>,
    ) -> usize {
        let mut repairs = 0;
        if let Some(p) = self.package
            && !packages.contains_key(&p)
        {
            self.package = None;
            repairs += 1;
        }
        let before = self.surfaces.len();
        self.surfaces.retain(|surface, finish| {
            surface_slug_ok(surface) && finishes.get(finish).is_some_and(|d| d.surface == *surface)
        });
        repairs += before - self.surfaces.len();
        repairs
    }
}

/// Where a room surface's resolved finish comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishSource {
    Package,
    Override,
    Assigned,
}

impl FinishSource {
    pub fn code(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Override => "override",
            Self::Assigned => "assigned",
        }
    }
}

/// Which rooms and packages directly refer to a finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishUsers {
    pub rooms: Vec<ElementId>,
    pub packages: Vec<FinishPackageId>,
}

impl FinishUsers {
    pub fn is_empty(&self) -> bool {
        self.rooms.is_empty() && self.packages.is_empty()
    }
}

fn surface_slug_ok(kind: &SurfaceKind) -> bool {
    valid_surface_slug(kind.as_str())
}

fn surface_slug_invalid(kind: &SurfaceKind) -> bool {
    !surface_slug_ok(kind)
}

fn trim_text(text: &mut String) -> usize {
    let trimmed = text.trim();
    if trimmed.len() == text.len() {
        return 0;
    }
    *text = trimmed.to_string();
    1
}

fn truncate_text(text: &mut String, max: usize) -> usize {
    match text.char_indices().nth(max) {
        Some((end, _)) => {
            text.truncate(end);
            1
        }
        None => 0,
    }
}

impl Project {
    pub fn finish_by_id(&self, id: FinishId) -> Option<&FinishDef> {
        self.finish_types.get(&id)
    }

    pub fn finish_by_code(&self, code: &str) -> Option<&FinishDef> {
        let code = code.trim();
        self.finish_types.values().find(|f| f.code.eq_ignore_ascii_case(code))
    }

    pub fn finish_package_by_id(&self, id: FinishPackageId) -> Option<&FinishPackage> {
        self.finish_packages.get(&id)
    }

    pub fn finish_package_by_code(&self, code: &str) -> Option<&FinishPackage> {
        let code = code.trim();
        self.finish_packages.values().find(|p| p.code.eq_ignore_ascii_case(code))
    }

    /// Rooms and packages that directly use finish `id`.
    pub fn finish_users(&self, id: FinishId) -> FinishUsers {
        let mut rooms: Vec<ElementId> = self
            .elements
            .values()
            .filter(|e| matches!(&e.kind, ElementKind::Room(r) if r.finishes.surfaces.values().any(|f| *f == id)))
            .map(|e| e.id)
            .collect();
        rooms.sort();
        let mut packages: Vec<FinishPackageId> =
            self.finish_packages.values().filter(|p| p.surfaces.values().any(|f| *f == id)).map(|p| p.id).collect();
        packages.sort();
        FinishUsers { rooms, packages }
    }

    /// Rooms that follow package `id`.
    pub fn finish_package_rooms(&self, id: FinishPackageId) -> Vec<ElementId> {
        let mut rooms: Vec<ElementId> = self
            .elements
            .values()
            .filter(|e| matches!(&e.kind, ElementKind::Room(r) if r.finishes.package == Some(id)))
            .map(|e| e.id)
            .collect();
        rooms.sort();
        rooms
    }

    /// Resolve a room's finish for `surface`.
    pub fn room_finish(&self, room: &Room, surface: &SurfaceKind) -> Option<(FinishId, FinishSource)> {
        room.finishes.resolved(self, surface)
    }
}

/// Repair finish catalogue, packages, room assignments and surface list of a
/// loaded project (see [`Project::repair`]). Returns the repairs made.
pub(crate) fn repair_finishes(project: &mut Project) -> usize {
    let mut repairs = 0;
    // Surface kinds: keep valid slugs only.
    let before = project.finish_surfaces.len();
    project.finish_surfaces.retain(surface_slug_ok);
    repairs += before - project.finish_surfaces.len();

    // Definitions: valid fields, unique ids/codes, limits.
    let mut seen_codes = BTreeSet::new();
    let before = project.finish_types.len();
    project.finish_types.retain(|id, def| {
        def.id = *id;
        def.repair();
        def.validate().is_ok() && seen_codes.insert(def.code.to_lowercase())
    });
    repairs += before - project.finish_types.len();
    if project.finish_types.len() > MAX_FINISHES {
        let excess: Vec<FinishId> = project.finish_types.keys().skip(MAX_FINISHES).copied().collect();
        for id in excess {
            project.finish_types.remove(&id);
            repairs += 1;
        }
    }
    let ids: Vec<FinishId> = project.finish_types.keys().copied().collect();
    for id in ids {
        if let Some(def) = project.finish_types.get_mut(&id) {
            repairs += def.repair();
        }
    }
    // Ensure build-up identities exist and are unique after repair.
    let mut seen_builds = BTreeSet::new();
    let mut fix_builds: Vec<(FinishId, Option<BuildUpId>)> = Vec::new();
    for (id, def) in &project.finish_types {
        if let Some(b) = &def.build_up
            && (b.id.0 == 0 || !seen_builds.insert(b.id))
        {
            fix_builds.push((*id, Some(b.id)));
        } else if let Some(b) = &def.build_up {
            seen_builds.insert(b.id);
        }
    }
    for (id, _) in fix_builds {
        let fresh = BuildUpId(project.alloc_id());
        if let Some(def) = project.finish_types.get_mut(&id)
            && let Some(b) = &mut def.build_up
        {
            b.id = fresh;
            if b.uid.is_nil() {
                b.uid = Uid::generate();
            }
            repairs += 1;
        }
    }
    for def in project.finish_types.values_mut() {
        if let Some(b) = &mut def.build_up
            && b.uid.is_nil()
        {
            b.uid = Uid::generate();
            repairs += 1;
        }
    }
    // Packages: drop dangling / mismatched entries, duplicate codes and empty packages.
    let finishes = project.finish_types.clone();
    let packages = &mut project.finish_packages;
    let mut seen_pkg = BTreeSet::new();
    let mut drop_pkgs = Vec::new();
    for (id, pkg) in packages.iter_mut() {
        pkg.id = *id;
        let before = pkg.surfaces.len();
        pkg.surfaces.retain(|surface, finish| {
            surface_slug_ok(surface) && finishes.get(finish).is_some_and(|d| d.surface == *surface)
        });
        repairs += before - pkg.surfaces.len();
        if pkg.validate_against(&finishes).is_ok() {
            repairs += pkg.repair(&finishes);
        }
        let ok = pkg.validate_against(&finishes).is_ok() && seen_pkg.insert(pkg.code.to_lowercase());
        if !ok {
            drop_pkgs.push(*id);
        }
    }
    for id in drop_pkgs {
        packages.remove(&id);
        repairs += 1;
    }
    if packages.len() > MAX_PACKAGES {
        let excess: Vec<FinishPackageId> = packages.keys().skip(MAX_PACKAGES).copied().collect();
        for id in excess {
            packages.remove(&id);
            repairs += 1;
        }
    }
    let pkg_ids: Vec<FinishPackageId> = packages.keys().copied().collect();
    for id in pkg_ids {
        if let Some(pkg) = packages.get_mut(&id) {
            repairs += pkg.repair(&finishes);
        }
    }
    let packages = project.finish_packages.clone();
    // Room assignments and custom surface registry.
    let mut custom_used: Vec<SurfaceKind> = Vec::new();
    let finished_rooms: Vec<ElementId> = project
        .elements
        .values()
        .filter(|e| matches!(&e.kind, ElementKind::Room(r) if !r.finishes.is_empty()))
        .map(|e| e.id)
        .collect();
    for id in finished_rooms {
        let Some(ElementKind::Room(room)) = project.elements.get_mut(&id).map(|e| &mut e.kind) else { continue };
        repairs += room.finishes.repair(&finishes, &packages);
        custom_used.extend(room.finishes.surfaces.keys().filter(|s| !s.is_builtin()).cloned());
        if let Some(pkg) = room.finishes.package.and_then(|p| packages.get(&p)) {
            custom_used.extend(pkg.surfaces.keys().filter(|s| !s.is_builtin()).cloned());
        }
    }
    for s in custom_used {
        if project.finish_surfaces.insert(s) {
            repairs += 1;
        }
    }
    // Custom surface kinds used by finishes.
    let surfaces: Vec<SurfaceKind> = project
        .finish_types
        .values()
        .filter(|d| !d.surface.is_builtin())
        .map(|d| d.surface.clone())
        .chain(project.finish_packages.values().flat_map(|p| p.surfaces.keys().cloned()))
        .filter(|s| !s.is_builtin())
        .collect();
    for s in surfaces {
        if project.finish_surfaces.insert(s) {
            repairs += 1;
        }
    }
    repairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(code: &str, surface: &str) -> FinishDef {
        FinishDef {
            id: FinishId(1),
            uid: Uid::generate(),
            code: code.into(),
            name: "Tile".into(),
            description: String::new(),
            surface: SurfaceKind::parse(surface).unwrap_or_else(SurfaceKind::floor),
            unit: FinishUnit::SquareMetre,
            classifications: Vec::new(),
            external_ids: Vec::new(),
            product_ref: None,
            attributes: Vec::new(),
            build_up: None,
        }
    }

    #[test]
    fn surface_kinds_validate_slugs() {
        assert_eq!(SurfaceKind::parse(" floor ").map(|s| s.as_str().to_string()), Some("floor".into()));
        assert!(SurfaceKind::parse("Worktop").is_none());
        assert!(SurfaceKind::parse("2nd").is_none());
        assert!(SurfaceKind::parse("").is_none());
        assert!(SurfaceKind::parse("wet-area").is_some());
        assert!(SurfaceKind::floor().is_builtin());
        assert!(!SurfaceKind::parse("worktop").unwrap_or_else(SurfaceKind::floor).is_builtin());
    }

    #[test]
    fn attributes_validate_types_allowed_and_range() {
        let mut a = FinishAttribute {
            name: "slip".into(),
            definition: "slip rating".into(),
            source: "catalogue".into(),
            value: FinishValue::Choice { value: "R9".into() },
            allowed: vec!["R9".into(), "R10".into()],
            min: None,
            max: None,
        };
        assert!(a.validate().is_ok());
        a.value = FinishValue::Choice { value: "R11".into() };
        assert!(a.validate().is_err());
        let mut b = FinishAttribute {
            name: "thickness".into(),
            definition: String::new(),
            source: String::new(),
            value: FinishValue::Number { value: 8.0, unit: "mm".into() },
            allowed: Vec::new(),
            min: Some(1.0),
            max: Some(10.0),
        };
        assert!(b.validate().is_ok());
        b.value = FinishValue::Number { value: 12.0, unit: "mm".into() };
        assert!(b.validate().is_err());
        b.min = Some(20.0);
        b.value = FinishValue::Number { value: 25.0, unit: "mm".into() };
        assert!(b.validate().is_err());
        let text = FinishAttribute {
            name: "colour".into(),
            definition: String::new(),
            source: String::new(),
            value: FinishValue::Text { value: "white".into() },
            allowed: vec!["white".into()],
            min: None,
            max: None,
        };
        assert!(text.validate().is_err());
    }

    #[test]
    fn layers_and_build_ups_validate() {
        let layer = FinishLayer {
            name: "Tile".into(),
            role: FinishLayerRole::Finish,
            thickness: Some(0.008),
            material: "Ceramic".into(),
            product_ref: Some(LibraryRef { library: "ZA".into(), key: "T1".into(), url: "https://example.com".into() }),
            note: String::new(),
        };
        assert!(layer.validate().is_ok());
        let mut bad = layer.clone();
        bad.thickness = Some(0.0);
        assert!(bad.validate().is_err());
        let build = FinishBuildUp { id: BuildUpId(1), uid: Uid::generate(), layers: vec![layer] };
        assert!(build.validate().is_ok());
        let empty = FinishBuildUp { id: BuildUpId(1), uid: Uid::generate(), layers: Vec::new() };
        assert!(empty.validate().is_err());
    }

    #[test]
    fn finish_validation_rejects_bad_fields() {
        let mut d = def("T1", "floor");
        assert!(d.validate().is_ok());
        d.code = " ".into();
        assert!(d.validate().is_err());
        d.code = "T1".into();
        d.name = String::new();
        assert!(d.validate().is_err());
        let mut other = def("T2", "floor");
        other.attributes = vec![
            FinishAttribute {
                name: "colour".into(),
                definition: String::new(),
                source: String::new(),
                value: FinishValue::Text { value: "white".into() },
                allowed: Vec::new(),
                min: None,
                max: None,
            },
            FinishAttribute {
                name: "Colour".into(),
                definition: String::new(),
                source: String::new(),
                value: FinishValue::Text { value: "grey".into() },
                allowed: Vec::new(),
                min: None,
                max: None,
            },
        ];
        assert!(other.validate().is_err());
    }

    #[test]
    fn repair_drops_duplicates_dangling_and_fixes_build_up_ids() {
        let mut p = Project::empty();
        let mut a = def(" T1 ", "floor");
        a.id = FinishId(10);
        a.build_up = Some(FinishBuildUp {
            id: BuildUpId(0),
            uid: Uid::default(),
            layers: vec![FinishLayer {
                name: " Tile ".into(),
                role: FinishLayerRole::Finish,
                thickness: Some(2.0),
                material: String::new(),
                product_ref: None,
                note: String::new(),
            }],
        });
        let mut b = def("t1", "floor");
        b.id = FinishId(11);
        p.finish_types.insert(a.id, a);
        p.finish_types.insert(b.id, b);
        p.finish_packages.insert(
            FinishPackageId(1),
            FinishPackage {
                id: FinishPackageId(1),
                uid: Uid::default(),
                code: "P1".into(),
                name: "Good".into(),
                surfaces: BTreeMap::from([(SurfaceKind::floor(), FinishId(10))]),
            },
        );
        p.finish_packages.insert(
            FinishPackageId(2),
            FinishPackage {
                id: FinishPackageId(2),
                uid: Uid::default(),
                code: "P2".into(),
                name: "Dangling".into(),
                surfaces: BTreeMap::from([(SurfaceKind::floor(), FinishId(999))]),
            },
        );
        p.finish_surfaces.insert(SurfaceKind("Bad Slug".into()));
        let repairs = p.repair();
        assert!(repairs > 0);
        assert_eq!(p.finish_types.len(), 1);
        let kept = p.finish_types.get(&FinishId(10)).unwrap();
        assert_eq!(kept.code, "T1");
        let build = kept.build_up.as_ref().unwrap();
        assert!(build.id.0 > 0);
        assert!(!build.uid.is_nil());
        assert_eq!(build.layers[0].name, "Tile");
        assert_eq!(build.layers[0].thickness, Some(1.0));
        assert!(p.finish_packages.contains_key(&FinishPackageId(1)));
        assert!(!p.finish_packages.contains_key(&FinishPackageId(2)));
        assert!(p.finish_surfaces.is_empty());
        assert!(!p.finish_packages[&FinishPackageId(1)].uid.is_nil());
        assert_eq!(p.repairs_needed(), 0);
    }

    #[test]
    fn room_finishes_resolution_and_repair() {
        let mut p = Project::empty();
        let tile = def("T1", "floor");
        let wall = def("P1", "wall");
        let mut pkg = FinishPackage {
            id: FinishPackageId(1),
            uid: Uid::generate(),
            code: "STD".into(),
            name: "Standard".into(),
            surfaces: BTreeMap::from([(SurfaceKind::floor(), FinishId(1)), (SurfaceKind::wall(), FinishId(2))]),
        };
        p.finish_types.insert(FinishId(1), FinishDef { id: FinishId(1), ..tile });
        p.finish_types.insert(FinishId(2), FinishDef { id: FinishId(2), ..wall });
        p.finish_packages.insert(pkg.id, pkg.clone());
        let mut r = RoomFinishes { package: Some(pkg.id), surfaces: BTreeMap::new() };
        assert_eq!(r.resolved(&p, &SurfaceKind::floor()).map(|(_, s)| s), Some(FinishSource::Package));
        r.surfaces.insert(SurfaceKind::wall(), FinishId(99));
        assert_eq!(r.repair(&p.finish_types, &p.finish_packages), 1);
        assert_eq!(r.resolved(&p, &SurfaceKind::wall()).map(|(_, s)| s), Some(FinishSource::Package));
        r.surfaces.insert(SurfaceKind::floor(), FinishId(2));
        assert_eq!(r.repair(&p.finish_types, &p.finish_packages), 1);
        r.package = Some(FinishPackageId(88));
        let _ = r.repair(&p.finish_types, &p.finish_packages);
        assert!(r.package.is_none());
        pkg.surfaces.clear();
        assert!(pkg.validate(&p).is_err());
    }

    #[test]
    fn serialization_round_trips() {
        let mut d = def("T1", "floor");
        d.attributes.push(FinishAttribute {
            name: "size".into(),
            definition: "tile size".into(),
            source: String::new(),
            value: FinishValue::Number { value: 300.0, unit: "mm".into() },
            allowed: Vec::new(),
            min: Some(0.0),
            max: None,
        });
        d.build_up = Some(FinishBuildUp {
            id: BuildUpId(4),
            uid: Uid::generate(),
            layers: vec![FinishLayer {
                name: "Tile".into(),
                role: FinishLayerRole::Finish,
                thickness: Some(0.008),
                material: "Ceramic".into(),
                product_ref: None,
                note: String::new(),
            }],
        });
        let text = serde_json::to_string(&d).unwrap_or_default();
        let back: FinishDef = serde_json::from_str(&text).unwrap_or_else(|_| def("X", "floor"));
        assert_eq!(back, d);
        let attr = serde_json::to_string(&d.attributes[0]).unwrap_or_default();
        assert!(attr.contains("\"type\":\"number\""));
        assert!(attr.contains("\"unit\":\"mm\""));
    }
}
