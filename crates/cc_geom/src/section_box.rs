//! Cutting geometry by a 3D view's section box (see
//! [`cc_core::section_box`]): what lies outside the box is taken away, for
//! the views and renderers that work on the solids themselves (the GPU
//! viewport discards the outside per pixel instead).

use crate::{Face, ModelGeometry, Ray, Solid};
use cc_core::section_box::{FIT_MARGIN, SectionBox};
use glam::DVec3;

/// Points within this of a side count as on it.
const ON_SIDE: f64 = 1e-9;

/// A polygon cut by the plane `n · p <= d` (Sutherland–Hodgman): the part
/// inside, possibly empty.
fn clip_polygon(verts: &[DVec3], n: DVec3, d: f64) -> Vec<DVec3> {
    let mut out = Vec::with_capacity(verts.len() + 2);
    let count = verts.len();
    for i in 0..count {
        let (a, b) = (verts[i], verts[(i + 1) % count]);
        let (da, db) = (n.dot(a) - d, n.dot(b) - d);
        let (a_in, b_in) = (da <= ON_SIDE, db <= ON_SIDE);
        if a_in {
            out.push(a);
        }
        if a_in != b_in {
            let t = da / (da - db);
            if t.is_finite() {
                out.push(a + (b - a) * t.clamp(0.0, 1.0));
            }
        }
    }
    out
}

/// A face's part inside the box, `None` when nothing (with any area) is.
pub fn clip_face(face: &Face, planes: &[(DVec3, f64); 6]) -> Option<Face> {
    let mut verts = face.verts.clone();
    for (n, d) in planes {
        if verts.iter().all(|p| n.dot(*p) <= *d + ON_SIDE) {
            continue;
        }
        verts = clip_polygon(&verts, *n, *d);
        if verts.len() < 3 {
            return None;
        }
    }
    let clipped = Face { verts, normal: face.normal, smooth: face.smooth };
    (clipped.area() > 1e-12).then_some(clipped)
}

/// The part of a solid inside the box: `None` when none of it is. Painted
/// faces keep their paint on what is left of them.
pub fn clip_solid(solid: &Solid, b: &SectionBox) -> Option<Solid> {
    let planes = b.planes();
    let mut out = solid.clone();
    out.faces.clear();
    out.painted.clear();
    for (i, face) in solid.faces.iter().enumerate() {
        if let Some(f) = clip_face(face, &planes) {
            if let Some(look) = solid.painted.get(&i) {
                out.painted.insert(out.faces.len(), look.clone());
            }
            out.faces.push(f);
        }
    }
    out.joined = solid.joined.iter().filter_map(|f| clip_face(f, &planes)).collect();
    (!out.faces.is_empty()).then_some(out)
}

/// The geometry with every solid cut by the box (solids wholly outside it
/// left out); the rest of the geometry is kept as it is.
pub fn clip_geometry(geom: &ModelGeometry, b: &SectionBox) -> ModelGeometry {
    let mut out = ModelGeometry { solids: Vec::new(), ..geom.clone() };
    out.solids = geom.solids.iter().filter_map(|s| clip_solid(s, b)).collect();
    out
}

/// The geometry a view shows through its section box: `geom` cut by it
/// when it is on, else `geom` itself.
pub fn shown<'a>(geom: &'a ModelGeometry, b: Option<&SectionBox>) -> std::borrow::Cow<'a, ModelGeometry> {
    match b {
        Some(b) if b.active && b.is_valid() => std::borrow::Cow::Owned(clip_geometry(geom, b)),
        _ => std::borrow::Cow::Borrowed(geom),
    }
}

/// Where `ray` runs inside the box: the distances along it (its direction
/// a unit vector or not) at which it enters and leaves, the entry not
/// before its origin; `None` when it misses the box.
pub fn ray_span(b: &SectionBox, ray: Ray) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for (n, d) in b.planes() {
        let (along, at) = (n.dot(ray.dir), n.dot(ray.origin) - d);
        if along.abs() < 1e-15 {
            if at > 0.0 {
                return None;
            }
            continue;
        }
        let t = -at / along;
        if along > 0.0 {
            t1 = t1.min(t);
        } else {
            t0 = t0.max(t);
        }
    }
    (t0 <= t1 && t0.is_finite()).then_some((t0, t1))
}

/// The nearest element `shown` accepts that `ray` hits inside the box, and
/// the distance along the ray: what lies outside the box is cut away, so
/// it neither is hit nor hides what is behind it.
pub fn pick(
    geom: &ModelGeometry,
    ray: Ray,
    b: &SectionBox,
    shown: &mut dyn FnMut(cc_core::ElementId) -> bool,
) -> Option<(cc_core::ElementId, f64)> {
    let (t0, t1) = ray_span(b, ray)?;
    let inside = Ray { origin: ray.origin + ray.dir * t0, dir: ray.dir };
    let (id, t) = geom.pick_where(inside, shown)?;
    (t <= t1 - t0).then_some((id, t0 + t))
}

/// An unturned box around the solids of `elements` with [`FIT_MARGIN`]
/// on every side; `None` when none of them has a solid.
pub fn fit(geom: &ModelGeometry, elements: impl IntoIterator<Item = cc_core::ElementId>) -> Option<SectionBox> {
    let ids: std::collections::BTreeSet<_> = elements.into_iter().collect();
    let (lo, hi) = geom
        .solids
        .iter()
        .filter(|s| ids.contains(&s.element))
        .flat_map(|s| s.faces.iter().flat_map(|f| f.verts.iter().copied()))
        .filter(|p| p.is_finite())
        .fold(None, |b: Option<(DVec3, DVec3)>, p| Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p)))))?;
    let m = DVec3::splat(FIT_MARGIN);
    Some(SectionBox::from_corners(lo - m, hi + m))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_core::{Category, ElementId};
    use glam::DVec2;

    fn cube() -> Solid {
        let mut s = Solid::new(ElementId(1), Category::Wall, [200, 200, 200]);
        s.add_box(DVec2::ZERO, DVec2::X, DVec2::Y, 0.0, 2.0, 0.0, 2.0, 0.0, 2.0);
        s
    }

    #[test]
    fn a_solid_half_inside_keeps_its_half() {
        let b = SectionBox::from_corners(DVec3::new(-1.0, -1.0, -1.0), DVec3::new(1.0, 3.0, 3.0));
        let s = clip_solid(&cube(), &b).unwrap();
        let (lo, hi) = s.bounds().unwrap();
        assert!((hi.x - 1.0).abs() < 1e-9 && lo.x.abs() < 1e-9, "{lo} {hi}");
        // The face beyond the box is gone; the cut ones remain (the box leaves the cut open).
        assert_eq!(s.faces.len(), 5);
    }

    #[test]
    fn a_solid_outside_is_left_out_and_one_inside_kept_whole() {
        let far = SectionBox::from_corners(DVec3::splat(5.0), DVec3::splat(6.0));
        assert!(clip_solid(&cube(), &far).is_none());
        let around = SectionBox::from_corners(DVec3::splat(-1.0), DVec3::splat(3.0));
        assert_eq!(clip_solid(&cube(), &around).unwrap().faces, cube().faces);
    }

    #[test]
    fn picking_skips_what_the_box_cuts_away() {
        let mut near = cube();
        near.element = ElementId(2);
        let mut far = cube();
        far.faces.iter_mut().for_each(|f| f.verts.iter_mut().for_each(|p| p.y += 5.0));
        let geom = ModelGeometry { solids: vec![near, far], ..Default::default() };
        let ray = Ray { origin: DVec3::new(1.0, -10.0, 1.0), dir: DVec3::Y };
        assert_eq!(geom.pick_where(ray, &mut |_| true).map(|h| h.0), Some(ElementId(2)));
        // A box around the far cube only: the near one is cut away and hides nothing.
        let b = SectionBox::from_corners(DVec3::new(-1.0, 4.0, -1.0), DVec3::new(3.0, 8.0, 3.0));
        let (id, t) = pick(&geom, ray, &b, &mut |_| true).unwrap();
        assert_eq!(id, ElementId(1));
        assert!((t - 15.0).abs() < 1e-9, "{t}");
        // The part of a solid inside the box is hit where the box cuts it.
        let cut = SectionBox::from_corners(DVec3::new(-1.0, 1.0, -1.0), DVec3::new(3.0, 1.5, 3.0));
        assert!(pick(&geom, ray, &cut, &mut |_| true).is_none());
        let miss = Ray { origin: DVec3::new(10.0, -10.0, 1.0), dir: DVec3::Y };
        assert!(pick(&geom, miss, &b, &mut |_| true).is_none());
    }

    #[test]
    fn fit_wraps_the_elements_with_a_margin() {
        let geom = ModelGeometry { solids: vec![cube()], ..Default::default() };
        let b = fit(&geom, [ElementId(1)]).unwrap();
        assert!(b.contains(DVec3::splat(-FIT_MARGIN + 1e-6), 0.0));
        assert!(!b.contains(DVec3::splat(-FIT_MARGIN - 1e-3), 0.0));
        assert!(fit(&geom, [ElementId(9)]).is_none());
    }
}
