//! Placed components kept from one build of the geometry to the next
//! (#829, #841). Working out the pieces of a detailed component (thousands
//! of faces) and joining them costs far more than the rest of a small
//! model, and nearly every edit leaves all but one of them as they were: a
//! build takes from the geometry before it those whose type, place and
//! values did not change.

use crate::Solid;
use cc_core::component::ComponentPart;
use cc_core::{Component, Element, ElementId, ElementKind, ElementType, ElementTypeId, Project};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

/// Numbers every component built, in any project (see [`ComponentMemo::stamp`]).
static NEXT: AtomicU64 = AtomicU64::new(1);

/// What the components of a geometry were made from.
#[derive(Debug, Clone, Default)]
pub struct ComponentMemo {
    materials: Vec<cc_core::Material>,
    types: BTreeMap<ElementTypeId, ElementType>,
    made: BTreeMap<ElementId, Made>,
}

/// What one placed component was made from.
#[derive(Debug, Clone)]
struct Made {
    type_id: ElementTypeId,
    level_z: f64,
    component: Component,
    stamp: u64,
}

impl ComponentMemo {
    pub(crate) fn new(project: &Project) -> Self {
        Self { materials: project.materials.clone(), ..Default::default() }
    }

    /// Note that `element` was built as `component`. A script decides its
    /// pieces as it runs, so components with one are always built again.
    pub(crate) fn note(&mut self, project: &Project, ty: &ElementType, element: &Element, component: &Component) {
        if matches!(&ty.data, cc_core::TypeData::Component { def, .. } if def.has_script()) {
            return;
        }
        self.types.entry(ty.id).or_insert_with(|| ty.clone());
        let made = Made {
            type_id: ty.id,
            level_z: project.level_elevation(element.level),
            component: component.clone(),
            stamp: NEXT.fetch_add(1, Ordering::Relaxed),
        };
        self.made.insert(element.id, made);
    }

    /// Forget the components whose solids were changed after they were
    /// built: cut by a join or painted.
    pub(crate) fn forget_changed(&mut self, project: &Project) {
        for (a, b) in &project.joins {
            self.made.remove(a);
            self.made.remove(b);
        }
        self.made.retain(|id, _| project.element(*id).is_some_and(|e| e.paints.is_empty()));
    }

    /// A number that stands for the solids of component `id` as they are
    /// now: as long as it stays, so do they. `None` for a component that is
    /// not kept between builds.
    pub fn stamp(&self, id: ElementId) -> Option<u64> {
        self.made.get(&id).map(|m| m.stamp)
    }
}

/// The components of an earlier geometry, to take those that did not change.
#[derive(Default)]
pub(crate) struct Prior {
    memo: ComponentMemo,
    kept: HashMap<ElementId, (Vec<ComponentPart>, Vec<Solid>)>,
}

impl Prior {
    /// Those of `previous`, which the new geometry replaces.
    pub(crate) fn taken(previous: crate::ModelGeometry, project: &Project) -> Self {
        let crate::ModelGeometry { solids, mut components, component_memo, .. } = previous;
        Self::new(component_memo, project, solids.into_iter(), |id| components.remove(&id))
    }

    /// Copies of those of `other`, which stays.
    pub(crate) fn copied(other: &crate::ModelGeometry, project: &Project) -> Self {
        let memo = other.component_memo.clone();
        let solids = other.solids.iter().filter(|s| memo.made.contains_key(&s.element)).cloned();
        Self::new(memo.clone(), project, solids, |id| other.components.get(&id).cloned())
    }

    fn new(
        mut memo: ComponentMemo,
        project: &Project,
        solids: impl Iterator<Item = Solid>,
        mut parts: impl FnMut(ElementId) -> Option<Vec<ComponentPart>>,
    ) -> Self {
        if memo.made.is_empty() || memo.materials != project.materials {
            return Self::default();
        }
        // Compared once per type, not per copy.
        memo.types.retain(|id, ty| project.element_type(*id).is_some_and(|now| now.data == ty.data && now.id == ty.id));
        let ComponentMemo { types, made, .. } = &mut memo;
        made.retain(|id, m| {
            types.contains_key(&m.type_id)
                && project.element(*id).is_some_and(|e| {
                    e.type_id == m.type_id
                        && project.level_elevation(e.level) == m.level_z
                        && matches!(&e.kind, ElementKind::Component(c) if *c == m.component)
                })
        });
        let mut kept: HashMap<ElementId, (Vec<ComponentPart>, Vec<Solid>)> = HashMap::new();
        for id in memo.made.keys() {
            if let Some(parts) = parts(*id) {
                kept.insert(*id, (parts, Vec::new()));
            }
        }
        for solid in solids {
            if let Some((_, own)) = kept.get_mut(&solid.element) {
                own.push(solid);
            }
        }
        Self { memo, kept }
    }

    /// The pieces and solids of component `id` when they are still right,
    /// noted in `memo` for the next build.
    pub(crate) fn take(&mut self, id: ElementId, memo: &mut ComponentMemo) -> Option<(Vec<ComponentPart>, Vec<Solid>)> {
        let found = self.kept.remove(&id)?;
        let made = self.memo.made.remove(&id)?;
        if !memo.types.contains_key(&made.type_id)
            && let Some(ty) = self.memo.types.remove(&made.type_id)
        {
            memo.types.insert(made.type_id, ty);
        }
        memo.made.insert(id, made);
        Some(found)
    }
}
