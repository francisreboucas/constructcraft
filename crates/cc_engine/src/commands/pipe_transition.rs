//! Transitions between pipe series (issue #688): the adapters that join
//! pipes of one series to the fittings of another, declared on the series
//! the fittings are of (see [`cc_core::Transition`]). Where pipes of two
//! series meet without one, `mep_fittings` reports the fitting as missing.

use super::edit;
use crate::error::{EngineError, Result};
use crate::refs::{self, Ref, finite};
use crate::registry::{Command, CommandKind};
use crate::session::Session;
use crate::t;
use cc_core::{PipeSeries, Project, Transition};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The series `r` names: one of the project, else a built-in one.
fn other<'a>(p: &'a Project, r: &Ref) -> Result<&'a PipeSeries> {
    let built_in = || match r {
        Ref::Name(code) => cc_core::pipe_catalog::series(code.trim()),
        Ref::Id(_) => None,
    };
    match refs::pipe_series(p, r) {
        Ok(id) => p.pipe_series_by_id(id).ok_or_else(|| EngineError::not_found("pipe series")),
        Err(e) => built_in().ok_or(e),
    }
}

/// One size of a series joined to one of another.
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SizePair {
    /// The size of `series`: a row's label (`d32`, `25 mm`, `3/4"`…), or the
    /// outlet of one of its saddles.
    pub from: String,
    /// The size of `to` it is joined to.
    pub to: String,
}

/// Declare the adapter between a project pipe series and another one (PVC
/// sockets to PE compression, say), or change it. Where pipes of both meet,
/// the fitting is then one of `series`, and an adapter joins it to each
/// pipe of `to`: `mep_fittings`, `pipe_takeoff`, labels and IFC list it as a
/// piece of kind `transition`. Two pipes in line take the adapter alone. One
/// undo step; `pipe_series_get` lists a series' `transitions`.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PipeTransitionSet {
    /// The series the fittings are of: a project series' id, code or name.
    pub series: Ref,
    /// The series of the pipes to adapt: a project series' id, code or name, or a built-in series' code.
    pub to: Ref,
    /// The adapter's name in lists, its sizes follow it (default: a generic one with both series).
    #[serde(default)]
    pub name: Option<String>,
    /// Distance between the two pipe ends in the adapter, meters (default: half the larger outside diameter).
    #[serde(default)]
    pub length: Option<f64>,
    /// The sizes the adapter comes in; other sizes are then missing. Default: every size, each joined to
    /// the size of the same label or of the nearest outside diameter (within 10%).
    #[serde(default)]
    pub sizes: Vec<SizePair>,
}

fn known_size(series: &PipeSeries, size: &str) -> Result<String> {
    series.row(size.trim()).map(|r| r.size.clone()).ok_or_else(|| {
        let sizes: Vec<&str> = series.pipes.iter().map(|r| r.size.as_str()).collect();
        let (code, sizes) = (&series.code, sizes.join(", "));
        EngineError::invalid(format!("unknown_size: series {code} has no size '{size}' ({sizes})"))
    })
}

/// A size of `series`, or the outlet of one of its saddles (a thread).
fn own_size(series: &PipeSeries, size: &str) -> Result<String> {
    let outlets = series.fittings.iter().filter(|f| f.kind == cc_core::FittingRowKind::Saddle);
    match outlets.filter_map(|f| f.size2.as_ref()).find(|o| *o == size.trim()) {
        Some(outlet) => Ok(outlet.clone()),
        None => known_size(series, size),
    }
}

/// Which end of a pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PipeEnd {
    Start,
    End,
}

/// What joins a branch to the pipe it ends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OutletArg {
    Auto,
    Tee,
    Saddle,
}

/// Choose what joins branches to the middle of the pipe they end on: a tee,
/// which cuts that pipe, or a saddle, a collar on the drilled pipe. By
/// default (`auto`) the rule of the pipe's series decides (`saddle_percent`
/// of `pipe_series_set`). A saddle is used where the series sells one (a
/// fitting row of kind `saddle`) for a branch square to the pipe, else a tee;
/// `mep_fittings` and `pipe_takeoff` list what is used.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PipeOutletSet {
    /// The branches: pipe ids.
    pub pipes: Vec<u64>,
    /// `auto`, `tee` or `saddle`.
    pub fitting: OutletArg,
    /// Only at this end of the branches, `start` or `end` (default: both).
    #[serde(default)]
    pub end: Option<PipeEnd>,
}

impl Command for PipeOutletSet {
    const NAME: &'static str = "pipe_outlet_set";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let ids = refs::elements(s.project(), &self.pipes)?;
        for id in &ids {
            if !matches!(s.project().element(*id).map(|e| &e.kind), Some(cc_core::ElementKind::Pipe(_))) {
                return Err(EngineError::invalid(format!("element {} is not a pipe", id.0)));
            }
        }
        let outlet = match self.fitting {
            OutletArg::Auto => cc_core::Outlet::Auto,
            OutletArg::Tee => cc_core::Outlet::Tee,
            OutletArg::Saddle => cc_core::Outlet::Saddle,
        };
        edit(s, t!("tx-pipe-outlet-set"), |e| {
            for id in &ids {
                if let Some(run) = e.element_mut(*id).and_then(|x| x.as_segment_mut()) {
                    let [start, end] = &mut run.outlets;
                    if self.end != Some(PipeEnd::End) {
                        *start = outlet;
                    }
                    if self.end != Some(PipeEnd::Start) {
                        *end = outlet;
                    }
                }
            }
            Ok(())
        })?;
        Ok(json!({ "changed": ids.iter().map(|id| id.0).collect::<Vec<_>>() }))
    }
}

impl Command for PipeTransitionSet {
    const NAME: &'static str = "pipe_transition_set";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        let id = refs::pipe_series(p, &self.series)?;
        let series = p.pipe_series_by_id(id).ok_or_else(|| EngineError::not_found("pipe series"))?;
        let to = other(p, &self.to)?;
        if to.code.eq_ignore_ascii_case(&series.code) {
            return Err(EngineError::invalid("a transition joins two different series"));
        }
        let mut sizes = Vec::with_capacity(self.sizes.len());
        for pair in &self.sizes {
            sizes.push((own_size(series, &pair.from)?, known_size(to, &pair.to)?));
        }
        let transition = Transition {
            to: to.code.clone(),
            name: self.name.unwrap_or_default().trim().to_string(),
            length: self.length.map(|l| finite(l, "length")).transpose()?,
            sizes,
        };
        let mut changed = series.clone();
        changed.set_transition(transition);
        changed.check().map_err(|e| EngineError::invalid(e.to_string()))?;
        let code = to.code.clone();
        edit(s, t!("tx-pipe-transition-set"), |e| {
            e.pipe_series_mut().insert(id, changed);
            Ok(())
        })?;
        Ok(json!({ "series": id.0, "to": code }))
    }
}

/// Remove the adapter between two pipe series (see `pipe_transition_set`):
/// fittings where their pipes meet are missing again. One undo step.
#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PipeTransitionDelete {
    /// The series that has the transition: its id, code or name.
    pub series: Ref,
    /// The code of the series it goes to (or its id or name, when the project has it).
    pub to: Ref,
}

impl Command for PipeTransitionDelete {
    const NAME: &'static str = "pipe_transition_delete";
    const KIND: CommandKind = CommandKind::Edit;
    fn run(self, s: &mut Session) -> Result<Value> {
        let p = s.project();
        let id = refs::pipe_series(p, &self.series)?;
        // The other series may be gone: then its code alone names it.
        let code = match (other(p, &self.to), &self.to) {
            (Ok(to), _) => to.code.clone(),
            (Err(_), Ref::Name(code)) => code.clone(),
            (Err(e), Ref::Id(_)) => return Err(e),
        };
        let found = p.pipe_series_by_id(id).and_then(|x| x.transition_to(&code)).map(|(i, _)| i);
        let Some(index) = found else {
            return Err(EngineError::not_found(format!("the series has no transition to '{code}'")));
        };
        edit(s, t!("tx-pipe-transition-delete"), |e| {
            if let Some(x) = e.pipe_series_mut().get_mut(&id)
                && index < x.transitions.len()
            {
                x.transitions.remove(index);
            }
            Ok(())
        })?;
        Ok(json!({ "series": id.0, "to": code }))
    }
}
