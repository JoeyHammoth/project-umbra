//! Analytic 3-D chords for A7's parametric forward model.
//!
//! A7 infers a void's parameters rather than a voxel field, so one likelihood
//! evaluation needs a path length per ray **without** rebuilding the operator.
//! [`chord_len`] is that path length: a closed-form intersection with the void
//! primitive, in metres, for the same `Primitive` the scene uses.
//!
//! # Units and rotation
//!
//! `origin` is in metres in world coordinates and `dir` need not be normalised;
//! the returned length is in metres and does not depend on `|dir|`. `Box` and
//! `Ellip` honour their `rot` quaternion (the 2-D slice model in
//! `umbra-forward::chords` deliberately does not, because slice scenes cannot
//! represent the third dimension). `Capsule` is the exact swept sphere: the
//! interval is the union of the finite cylinder and the two end caps, which is
//! contiguous because the capsule is convex.
//!
//! # Why the tests compare against the DDA
//!
//! The DDA is the independent implementation of the same geometry. A closed
//! form that agrees with its own arithmetic is not evidence; a closed form that
//! agrees with the voxel traversal to the grid's own resolution is. The
//! comparison runs in the slice plane, where `traverse_2d` and
//! [`Primitive::contains_xy`] describe the same solid, and the 3-D-only cases
//! (rotation, the capsule's caps, the prism's extrusion) are pinned by their own
//! exact answers.

use umbra_core::{Primitive, Quat};

/// Length of the chord through `primitive` along `origin + t * dir`, in metres.
///
/// Returns `0.0` when the ray misses, when `dir` is not a usable direction, or
/// when the primitive is degenerate.
pub fn chord_len(primitive: &Primitive, origin: [f32; 3], dir: [f32; 3]) -> f32 {
    let norm = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return 0.0;
    }
    let o = [
        f64::from(origin[0]),
        f64::from(origin[1]),
        f64::from(origin[2]),
    ];
    let d = [
        f64::from(dir[0] / norm),
        f64::from(dir[1] / norm),
        f64::from(dir[2] / norm),
    ];
    let length = match primitive {
        Primitive::Box { c, half, rot } => box_chord(*c, *half, rot, o, d),
        Primitive::Ellip { c, semi, rot } => ellipsoid_chord(*c, *semi, rot, o, d),
        Primitive::Capsule { a, b, r } => capsule_chord(*a, *b, *r, o, d),
        Primitive::Prism2D { polygon, extent } => prism_chord(polygon, *extent, o, d),
    };
    if length.is_finite() && length > 0.0 {
        length as f32
    } else {
        0.0
    }
}

fn vec3(value: [f32; 3]) -> [f64; 3] {
    [
        f64::from(value[0]),
        f64::from(value[1]),
        f64::from(value[2]),
    ]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Rotates `v` by the **inverse** of `q`, which is what world → local needs.
///
/// The quaternion is normalised first: a scene is allowed to carry an
/// unnormalised one, and silently scaling a rotation would rotate the primitive
/// by the wrong angle.
fn inverse_rotate(q: &Quat, v: [f64; 3]) -> [f64; 3] {
    let norm = (q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z).sqrt();
    if !norm.is_finite() || norm <= 0.0 {
        return v;
    }
    let (w, x, y, z) = (
        f64::from(q.w / norm),
        f64::from(-q.x / norm),
        f64::from(-q.y / norm),
        f64::from(-q.z / norm),
    );
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + (y * t[2] - z * t[1]),
        v[1] + w * t[1] + (z * t[0] - x * t[2]),
        v[2] + w * t[2] + (x * t[1] - y * t[0]),
    ]
}

/// Slab clipping in the box's own frame.
fn box_chord(c: [f32; 3], half: [f32; 3], rot: &Quat, o: [f64; 3], d: [f64; 3]) -> f64 {
    if half.iter().any(|h| *h <= 0.0) {
        return 0.0;
    }
    let local_o = inverse_rotate(rot, sub(o, vec3(c)));
    let local_d = inverse_rotate(rot, d);
    let mut enter = f64::NEG_INFINITY;
    let mut exit = f64::INFINITY;
    for axis in 0..3 {
        let lo = -f64::from(half[axis]);
        let hi = f64::from(half[axis]);
        if local_d[axis].abs() < 1e-12 {
            if local_o[axis] < lo || local_o[axis] > hi {
                return 0.0;
            }
            continue;
        }
        let inv = 1.0 / local_d[axis];
        let t1 = (lo - local_o[axis]) * inv;
        let t2 = (hi - local_o[axis]) * inv;
        enter = enter.max(t1.min(t2));
        exit = exit.min(t1.max(t2));
    }
    // The chord belongs to the ray, not the whole line: a detector looking away
    // from the void has zero path through it.
    (exit - enter.max(0.0)).max(0.0)
}

/// Quadratic through a unit sphere after scaling by the semi-axes.
fn ellipsoid_chord(c: [f32; 3], semi: [f32; 3], rot: &Quat, o: [f64; 3], d: [f64; 3]) -> f64 {
    if semi.iter().any(|s| *s <= 0.0) {
        return 0.0;
    }
    let p = inverse_rotate(rot, sub(o, vec3(c)));
    let v = inverse_rotate(rot, d);
    let p = [
        p[0] / f64::from(semi[0]),
        p[1] / f64::from(semi[1]),
        p[2] / f64::from(semi[2]),
    ];
    let v = [
        v[0] / f64::from(semi[0]),
        v[1] / f64::from(semi[1]),
        v[2] / f64::from(semi[2]),
    ];
    let a = dot(v, v);
    let b = 2.0 * dot(p, v);
    let cc = dot(p, p) - 1.0;
    let disc = b * b - 4.0 * a * cc;
    if a <= 0.0 || disc <= 0.0 {
        return 0.0;
    }
    let root = disc.sqrt();
    let t1 = ((-b - root) / (2.0 * a)).max(0.0);
    let t2 = (-b + root) / (2.0 * a);
    (t2 - t1).max(0.0)
}

/// Union of the finite cylinder and the two end-cap spheres.
fn capsule_chord(a: [f32; 3], b: [f32; 3], r: f32, o: [f64; 3], d: [f64; 3]) -> f64 {
    let radius = f64::from(r);
    if radius <= 0.0 {
        return 0.0;
    }
    let start = vec3(a);
    let end = vec3(b);
    let axis = sub(end, start);
    let length = dot(axis, axis).sqrt();
    if length <= 1e-12 {
        return sphere_chord(start, radius, o, d);
    }
    let axis_unit = scale(axis, 1.0 / length);
    let rel = sub(o, start);

    // Finite cylinder: inside the radius in the perpendicular plane and within
    // the segment's axial extent.
    let axial_o = dot(rel, axis_unit);
    let axial_d = dot(d, axis_unit);
    let perp_o = sub(rel, scale(axis_unit, axial_o));
    let perp_d = sub(d, scale(axis_unit, axial_d));
    let qa = dot(perp_d, perp_d);
    let qb = 2.0 * dot(perp_o, perp_d);
    let qc = dot(perp_o, perp_o) - radius * radius;
    let mut cylinder: Option<(f64, f64)> = None;
    // The perpendicular quadratic degenerates when the ray is parallel to the
    // axis, which is still a valid chord through the cylinder, not a miss.
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    let mut parallel_hit = false;
    if qa > 1e-18 {
        let disc = qb * qb - 4.0 * qa * qc;
        if disc > 0.0 {
            let root = disc.sqrt();
            lo = (-qb - root) / (2.0 * qa);
            hi = (-qb + root) / (2.0 * qa);
        }
    } else if qc <= 0.0 {
        // Inside the radius for every `t`: the axial slab alone bounds it.
        parallel_hit = true;
    }
    if lo < hi || parallel_hit {
        // Clip to the axial slab, where the cylinder ends.
        if axial_d.abs() < 1e-12 {
            if axial_o < 0.0 || axial_o > length {
                lo = 1.0;
                hi = 0.0;
            }
        } else {
            let t0 = (0.0 - axial_o) / axial_d;
            let t1 = (length - axial_o) / axial_d;
            lo = lo.max(t0.min(t1));
            hi = hi.min(t0.max(t1));
        }
        lo = lo.max(0.0);
        if hi > lo {
            cylinder = Some((lo, hi));
        }
    }

    let intervals = [
        cylinder,
        sphere_interval(start, radius, o, d),
        sphere_interval(end, radius, o, d),
    ];
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for interval in intervals.into_iter().flatten() {
        lo = lo.min(interval.0);
        hi = hi.max(interval.1);
    }
    if hi > lo {
        hi - lo
    } else {
        0.0
    }
}

fn sphere_chord(centre: [f64; 3], radius: f64, o: [f64; 3], d: [f64; 3]) -> f64 {
    match sphere_interval(centre, radius, o, d) {
        Some((lo, hi)) => hi - lo,
        None => 0.0,
    }
}

/// `t` interval where `|o + t d − centre| ≤ radius`, if the ray meets it.
fn sphere_interval(centre: [f64; 3], radius: f64, o: [f64; 3], d: [f64; 3]) -> Option<(f64, f64)> {
    let rel = sub(o, centre);
    let a = dot(d, d);
    let b = 2.0 * dot(rel, d);
    let c = dot(rel, rel) - radius * radius;
    let disc = b * b - 4.0 * a * c;
    if a <= 0.0 || disc <= 0.0 {
        return None;
    }
    let root = disc.sqrt();
    let lo = ((-b - root) / (2.0 * a)).max(0.0);
    let hi = (-b + root) / (2.0 * a);
    if hi > lo {
        Some((lo, hi))
    } else {
        None
    }
}

/// Half-plane clipping in `xy` intersected with the extrusion slab in `z`.
fn prism_chord(polygon: &[[f32; 2]], extent: [f32; 2], o: [f64; 3], d: [f64; 3]) -> f64 {
    if polygon.len() < 3 || extent[1] <= extent[0] {
        return 0.0;
    }
    let mut enter = f64::NEG_INFINITY;
    let mut exit = f64::INFINITY;
    // Extrusion first: the polygon is unbounded along z otherwise.
    if d[2].abs() < 1e-12 {
        if o[2] < f64::from(extent[0]) || o[2] > f64::from(extent[1]) {
            return 0.0;
        }
    } else {
        let t1 = (f64::from(extent[0]) - o[2]) / d[2];
        let t2 = (f64::from(extent[1]) - o[2]) / d[2];
        enter = enter.max(t1.min(t2));
        exit = exit.min(t1.max(t2));
    }

    let count = polygon.len() as f32;
    let centroid = polygon.iter().fold([0.0f32, 0.0], |acc, vertex| {
        [acc[0] + vertex[0] / count, acc[1] + vertex[1] / count]
    });
    for index in 0..polygon.len() {
        let a = polygon[index];
        let b = polygon[(index + 1) % polygon.len()];
        let edge = [b[0] - a[0], b[1] - a[1]];
        let mut normal = [edge[1], -edge[0]];
        let norm = (normal[0] * normal[0] + normal[1] * normal[1]).sqrt();
        if norm < 1e-12 {
            continue;
        }
        normal = [normal[0] / norm, normal[1] / norm];
        if (centroid[0] - a[0]) * normal[0] + (centroid[1] - a[1]) * normal[1] > 0.0 {
            normal = [-normal[0], -normal[1]];
        }
        let distance = (o[0] - f64::from(a[0])) * f64::from(normal[0])
            + (o[1] - f64::from(a[1])) * f64::from(normal[1]);
        let slope = d[0] * f64::from(normal[0]) + d[1] * f64::from(normal[1]);
        if slope.abs() < 1e-12 {
            if distance > 0.0 {
                return 0.0;
            }
            continue;
        }
        let t = -distance / slope;
        if slope > 0.0 {
            exit = exit.min(t);
        } else {
            enter = enter.max(t);
        }
    }
    (exit - enter.max(0.0)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbra_core::{Grid2, Quat};
    use umbra_forward::dda::traverse_2d;

    fn unit_box() -> Primitive {
        Primitive::Box {
            c: [0.0, 0.0, 0.0],
            half: [1.0, 1.0, 1.0],
            rot: Quat::IDENTITY,
        }
    }

    fn about_z(angle: f32) -> Quat {
        Quat::new((angle / 2.0).cos(), 0.0, 0.0, (angle / 2.0).sin())
    }

    /// Sums the DDA's cell lengths whose centres the slice predicate calls inside.
    ///
    /// This is the voxel model's answer to "how much of the ray is inside the
    /// primitive", with nothing shared with the closed form but the predicate.
    fn dda_chord(primitive: &Primitive, origin: [f32; 2], dir: [f32; 2], n: u32) -> f32 {
        let span = 4.0f32;
        let h = span / n as f32;
        let grid = Grid2::new([n, n], [-2.0, -2.0], h);
        let hits = traverse_2d(&grid, origin, dir, 100.0);
        let cells = n as usize;
        let mut total = 0.0;
        for hit in hits {
            let i = hit.index % cells;
            let j = hit.index / cells;
            let centre = [-2.0 + (i as f32 + 0.5) * h, -2.0 + (j as f32 + 0.5) * h];
            if primitive.contains_xy(centre) {
                total += hit.length_m;
            }
        }
        total
    }

    #[test]
    fn a_box_chord_is_its_width_straight_through() {
        let len = chord_len(&unit_box(), [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!((len - 2.0).abs() < 1e-6, "chord = {len}");
    }

    #[test]
    fn a_rotated_box_widens_the_chord_by_the_rotation() {
        // A 2x2 square turned 45° about z meets an x-directed ray across
        // 2/cos 45° = 2*sqrt(2).
        let boxed = Primitive::Box {
            c: [0.0, 0.0, 0.0],
            half: [1.0, 1.0, 1.0],
            rot: about_z(std::f32::consts::FRAC_PI_4),
        };
        let len = chord_len(&boxed, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let expected = 2.0 * 2f32.sqrt();
        assert!(
            (len - expected).abs() / expected < 1e-5,
            "chord = {len}, expected {expected}"
        );
    }

    #[test]
    fn an_ellipsoid_chord_is_twice_the_semi_axis_on_each_axis() {
        let ellipsoid = Primitive::Ellip {
            c: [0.0, 0.0, 0.0],
            semi: [2.0, 1.0, 1.0],
            rot: Quat::IDENTITY,
        };
        assert!((chord_len(&ellipsoid, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]) - 4.0).abs() < 1e-5);
        assert!((chord_len(&ellipsoid, [0.0, -5.0, 0.0], [0.0, 1.0, 0.0]) - 2.0).abs() < 1e-5);
    }

    #[test]
    fn rotating_the_ellipsoid_moves_the_long_axis() {
        let ellipsoid = Primitive::Ellip {
            c: [0.0, 0.0, 0.0],
            semi: [2.0, 1.0, 1.0],
            rot: about_z(std::f32::consts::FRAC_PI_2),
        };
        assert!((chord_len(&ellipsoid, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]) - 2.0).abs() < 1e-5);
        assert!((chord_len(&ellipsoid, [0.0, -5.0, 0.0], [0.0, 1.0, 0.0]) - 4.0).abs() < 1e-5);
    }

    #[test]
    fn a_capsule_chord_along_its_axis_includes_both_caps() {
        let capsule = Primitive::Capsule {
            a: [-1.0, 0.0, 0.0],
            b: [1.0, 0.0, 0.0],
            r: 0.5,
        };
        assert!((chord_len(&capsule, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]) - 3.0).abs() < 1e-5);
    }

    #[test]
    fn a_capsule_chord_across_the_middle_is_its_diameter() {
        let capsule = Primitive::Capsule {
            a: [-1.0, 0.0, 0.0],
            b: [1.0, 0.0, 0.0],
            r: 0.5,
        };
        // Perpendicular to the axis at its midpoint: the cylinder's diameter.
        assert!((chord_len(&capsule, [0.0, 0.0, 5.0], [0.0, 0.0, -1.0]) - 1.0).abs() < 1e-5);
        // Parallel to the axis from the midpoint: 2 m of cylinder plus a cap.
        assert!((chord_len(&capsule, [5.0, 0.0, 0.0], [-1.0, 0.0, 0.0]) - 3.0).abs() < 1e-5);
        // Off-axis but still through the cylinder: 2*sqrt(r^2 - y^2).
        // Along the axis at y = 0.2 the chord is the 2 m cylinder plus a cap at
        // each end: 2 + 2*sqrt(r^2 - y^2).
        let off = 2.0 + 2.0 * (0.5f32 * 0.5 - 0.2 * 0.2).sqrt();
        let len = chord_len(&capsule, [-5.0, 0.2, 0.0], [1.0, 0.0, 0.0]);
        assert!((len - off).abs() < 1e-5, "chord = {len}, expected {off}");
    }

    #[test]
    fn a_capsule_chord_through_an_end_cap_matches_the_sphere() {
        // Beyond the segment's end (x = -0.4) only the cap is in the way, so
        // the chord is the sphere's own chord at that offset: 0.6 m.
        let capsule = Primitive::Capsule {
            a: [0.0, 0.0, 0.0],
            b: [2.0, 0.0, 0.0],
            r: 0.5,
        };
        let expected = 2.0 * (0.25f32 - 0.4 * 0.4).sqrt();
        let len = chord_len(&capsule, [-0.4, -5.0, 0.0], [0.0, 1.0, 0.0]);
        assert!((len - expected).abs() < 1e-5, "chord = {len}");
    }

    #[test]
    fn a_prism_chord_honours_the_extrusion_and_the_polygon() {
        let prism = Primitive::Prism2D {
            polygon: vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
            extent: [-0.5, 0.5],
        };
        assert!((chord_len(&prism, [0.0, 0.0, -5.0], [0.0, 0.0, 1.0]) - 1.0).abs() < 1e-5);
        assert!((chord_len(&prism, [-5.0, 0.0, 0.0], [1.0, 0.0, 0.0]) - 2.0).abs() < 1e-5);
        assert_eq!(chord_len(&prism, [0.0, 5.0, 0.0], [0.0, 1.0, 0.0]), 0.0);
    }

    #[test]
    fn a_ray_that_misses_returns_zero() {
        assert_eq!(
            chord_len(&unit_box(), [0.0, 5.0, 0.0], [1.0, 0.0, 0.0]),
            0.0
        );
        assert_eq!(
            chord_len(&unit_box(), [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            0.0
        );
    }

    #[test]
    fn the_closed_form_agrees_with_the_dda_for_a_box() {
        let n = 8000;
        let primitive = Primitive::Box {
            c: [0.0, 0.0, 0.0],
            half: [1.0, 1.0, 1.0],
            rot: Quat::IDENTITY,
        };
        let analytic = chord_len(&primitive, [-3.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let voxels = dda_chord(&primitive, [-3.0, 0.0], [1.0, 0.0], n);
        let relative = (analytic - voxels).abs() / analytic;
        assert!(
            relative < 1e-3,
            "box: closed form {analytic}, DDA {voxels}, relative {relative}"
        );
    }

    #[test]
    fn the_closed_form_agrees_with_the_dda_for_an_ellipsoid() {
        let n = 8000;
        let primitive = Primitive::Ellip {
            c: [0.0, 0.0, 0.0],
            semi: [1.0, 0.5, 0.5],
            rot: Quat::IDENTITY,
        };
        let analytic = chord_len(&primitive, [-3.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let voxels = dda_chord(&primitive, [-3.0, 0.0], [1.0, 0.0], n);
        let relative = (analytic - voxels).abs() / analytic;
        assert!(
            relative < 1e-3,
            "ellipsoid: closed form {analytic}, DDA {voxels}, relative {relative}"
        );
    }

    #[test]
    fn the_closed_form_agrees_with_the_dda_for_a_capsule() {
        let n = 8000;
        let primitive = Primitive::Capsule {
            a: [-1.0, 0.0, 0.0],
            b: [1.0, 0.0, 0.0],
            r: 0.5,
        };
        let analytic = chord_len(&primitive, [-3.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        let voxels = dda_chord(&primitive, [-3.0, 0.0], [1.0, 0.0], n);
        let relative = (analytic - voxels).abs() / analytic;
        assert!(
            relative < 1e-3,
            "capsule: closed form {analytic}, DDA {voxels}, relative {relative}"
        );
    }
}
