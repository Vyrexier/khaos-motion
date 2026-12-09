//! Layer rigging: parenting (AE "Parent & Link"), Null and Group layers, world transforms,
//! stack reordering and markers. Pure data; the renderer and viewer both call `world`.
use crate::anim::Prop;
use crate::project::{Comp, LayerKind, Marker};
use uuid::Uuid;

/// A layer's placement on screen: position of its center, rotation (radians), uniform scale,
/// plus what a Group parent passes down (opacity and visibility).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    pub x: f64,
    pub y: f64,
    pub rot: f64,
    pub scale: f64,
    pub opacity: f64,
    pub visible: bool,
}

impl World {
    const IDENTITY: World = World { x: 0.0, y: 0.0, rot: 0.0, scale: 1.0, opacity: 1.0, visible: true };

    /// `self` is the parent; `l` is a child's local transform.
    fn then(&self, l: &World) -> World {
        let (s, c) = self.rot.sin_cos();
        World {
            x: self.x + self.scale * (c * l.x - s * l.y),
            y: self.y + self.scale * (s * l.x + c * l.y),
            rot: self.rot + l.rot,
            scale: self.scale * l.scale,
            opacity: self.opacity * l.opacity,
            visible: self.visible && l.visible,
        }
    }

    /// Point in this space → world, and back.
    pub fn to_world(&self, x: f64, y: f64) -> (f64, f64) {
        let (s, c) = self.rot.sin_cos();
        (self.x + self.scale * (c * x - s * y), self.y + self.scale * (s * x + c * y))
    }

    pub fn to_local(&self, wx: f64, wy: f64) -> (f64, f64) {
        let (dx, dy) = ((wx - self.x) / self.scale.max(1e-9), (wy - self.y) / self.scale.max(1e-9));
        let (s, c) = (-self.rot).sin_cos();
        (c * dx - s * dy, s * dx + c * dy)
    }

    /// A screen-space move expressed in this space (for dragging a child of a rotated/scaled parent).
    pub fn delta_to_local(&self, dx: f64, dy: f64) -> (f64, f64) {
        let (s, c) = (-self.rot).sin_cos();
        let k = 1.0 / self.scale.max(1e-9);
        ((c * dx - s * dy) * k, (s * dx + c * dy) * k)
    }
}

fn local(comp: &Comp, i: usize, t: f64, lock: bool) -> World {
    let l = &comp.layers[i];
    let tr = &l.transform;
    // Frame Lock holds the layer's clock; Wiggle adds to its own transform (children follow)
    let t = if lock { l.local_time(t) } else { t };
    let w = crate::fx::wiggle(&l.effects, t);
    let pos = l.position_at(t);
    // Auto-Orient: face the way the layer travels on its path (Rotation adds to that)
    let mut turn = 0.0;
    if tr.orient {
        let flat = crate::anim::Prop::new(0.0);
        let h = crate::motion::heading([&tr.x, &tr.y, l.three.as_ref().map(|th| &th.z).unwrap_or(&flat)], &tr.spatial, t);
        if h[0].hypot(h[1]) > 1e-6 {
            turn = h[1].atan2(h[0]);
        }
    }
    // opacity and visibility pass down only from Group parents, like AM groups (AE parents don't)
    World {
        x: pos[0] + w.x,
        y: pos[1] + w.y,
        rot: (tr.rotation.value_at(t) + w.rotation).to_radians() + turn,
        scale: (tr.scale.value_at(t) + w.scale) / 100.0,
        opacity: ((tr.opacity.value_at(t) + w.opacity) / 100.0).clamp(0.0, 1.0),
        visible: l.visible,
    }
}

fn index(comp: &Comp, id: Uuid) -> Option<usize> {
    comp.layers.iter().position(|l| l.id == id)
}

/// World placement of layer `id` at time `t` (walks the parent chain; cycles are cut).
pub fn world(comp: &Comp, id: Uuid, t: f64) -> Option<World> {
    world_with(comp, id, t, true)
}

/// `world` without the layer's own Frame Lock: the in-between times Blur drop blurs across.
pub fn world_unlocked(comp: &Comp, id: Uuid, t: f64) -> Option<World> {
    world_with(comp, id, t, false)
}

/// Where a layer riding `f` is at `t`: a point on the other layer's mask path in comp space,
/// and the path's direction there.
pub fn follow_point(comp: &Comp, f: &crate::project::Follow, t: f64) -> Option<(f64, f64, f64)> {
    let src = comp.layers.iter().find(|l| l.id == f.layer)?;
    let mask = src.masks.get(f.mask)?;
    // the path layer's own placement, without its own follow (no chains of riders)
    let sw = world_inner(comp, f.layer, t, true, false)?;
    let pts: Vec<[f64; 2]> = mask.path_at(t).flatten().into_iter().map(|p| { let (x, y) = sw.to_world(p[0], p[1]); [x, y] }).collect();
    let len = crate::path::length(&pts);
    let (p, angle) = crate::path::point_at(&pts, len * (f.progress.value_at(t) / 100.0).clamp(0.0, 1.0))?;
    Some((p[0], p[1], angle))
}

fn world_with(comp: &Comp, id: Uuid, t: f64, lock_self: bool) -> Option<World> {
    world_inner(comp, id, t, lock_self, true)
}

fn world_inner(comp: &Comp, id: Uuid, t: f64, lock_self: bool, ride: bool) -> Option<World> {
    let mut chain = Vec::new();
    let mut cur = Some(id);
    while let Some(c) = cur {
        let i = index(comp, c)?;
        if chain.contains(&i) || chain.len() > 64 {
            break;
        }
        chain.push(i);
        cur = comp.layers[i].parent;
    }
    let mut w = World::IDENTITY;
    for (n, &i) in chain.iter().enumerate().rev() {
        let is_self = n == 0;
        let mut l = local(comp, i, t, lock_self || !is_self);
        if !is_self && !matches!(comp.layers[i].kind, LayerKind::Group) {
            l.opacity = 1.0;
            l.visible = true;
        }
        w = w.then(&l);
    }
    // riding a path: the path decides where the layer is (and its turn, when it orients)
    if ride
        && let Some(f) = comp.layers.iter().find(|l| l.id == id).and_then(|l| l.follow.as_ref())
        && f.layer != id
        && let Some((x, y, angle)) = follow_point(comp, f, t)
    {
        w.x = x;
        w.y = y;
        if f.orient {
            w.rot += angle;
        }
    }
    Some(w)
}

/// The parent of the parent of …: true if `ancestor` is above `id` in the chain.
pub fn is_descendant(comp: &Comp, id: Uuid, ancestor: Uuid) -> bool {
    let mut cur = index(comp, id).and_then(|i| comp.layers[i].parent);
    let mut steps = 0;
    while let Some(c) = cur {
        if c == ancestor {
            return true;
        }
        steps += 1;
        if steps > 64 {
            return true; // treat a broken (cyclic) chain as a cycle
        }
        cur = index(comp, c).and_then(|i| comp.layers[i].parent);
    }
    false
}

/// Can `child` be parented to `parent` without making a loop?
pub fn can_parent(comp: &Comp, child: Uuid, parent: Uuid) -> bool {
    child != parent && !is_descendant(comp, parent, child)
}

/// Offset every key and the static value of a prop by `d` (keeps animation shape when re-parenting).
fn shift(p: &mut Prop, d: f64) {
    p.v += d;
    for k in &mut p.keys {
        k.v += d;
    }
}

fn scale_prop(p: &mut Prop, k: f64) {
    p.v *= k;
    for key in &mut p.keys {
        key.v *= k;
    }
}

/// Set (or clear) the parent of several layers at once without them jumping on screen:
/// their transform is converted into the new parent's space at time `t`, like AE.
/// Layers that would create a loop are skipped. Returns how many were linked.
pub fn set_parent(comp: &mut Comp, ids: &[Uuid], parent: Option<Uuid>, t: f64) -> usize {
    let mut n = 0;
    for &id in ids {
        if let Some(p) = parent
            && !can_parent(comp, id, p)
        {
            continue;
        }
        let Some(before) = world(comp, id, t) else { continue };
        let space = match parent {
            Some(p) => match world(comp, p, t) {
                Some(w) => World { opacity: 1.0, visible: true, ..w },
                None => continue,
            },
            None => World::IDENTITY,
        };
        let (lx, ly) = space.to_local(before.x, before.y);
        let Some(i) = index(comp, id) else { continue };
        let tr = &mut comp.layers[i].transform;
        let (x0, y0) = (tr.x.value_at(t), tr.y.value_at(t));
        shift(&mut tr.x, lx - x0);
        shift(&mut tr.y, ly - y0);
        let r0 = tr.rotation.value_at(t);
        shift(&mut tr.rotation, (before.rot - space.rot).to_degrees() - r0);
        let s0 = tr.scale.value_at(t);
        if s0.abs() > 1e-9 {
            scale_prop(&mut tr.scale, (before.scale / space.scale.max(1e-9) * 100.0) / s0);
        }
        comp.layers[i].parent = parent;
        n += 1;
    }
    n
}

/// Move the given layers so they sit just above the layer at `target` (stack order index, 0 = top),
/// keeping their relative order. Used by drag-to-reorder in the timeline.
pub fn move_layers_to(comp: &mut Comp, ids: &[Uuid], target: usize) {
    let target_id = comp.layers.get(target).map(|l| l.id);
    let mut moving: Vec<_> = Vec::new();
    comp.layers.retain(|l| {
        if ids.contains(&l.id) {
            moving.push(l.clone());
            false
        } else {
            true
        }
    });
    let at = match target_id {
        Some(tid) if !ids.contains(&tid) => index(comp, tid).unwrap_or(comp.layers.len()),
        _ => target.min(comp.layers.len()),
    };
    for (k, l) in moving.into_iter().enumerate() {
        comp.layers.insert(at + k, l);
    }
}

/// After a drag in the timeline: a layer dropped right under a Group, or under a layer inside one,
/// joins that Group; dropped anywhere else it leaves its Group (links to Nulls are kept).
/// Layers keep their look either way.
pub fn regroup(comp: &mut Comp, ids: &[Uuid], t: f64) {
    let mut order: Vec<Uuid> = ids.to_vec();
    order.sort_by_key(|id| index(comp, *id).unwrap_or(usize::MAX));
    for id in order {
        let Some(i) = index(comp, id) else { continue };
        let group_of = |l: &crate::project::Layer| -> Option<Uuid> {
            if matches!(l.kind, LayerKind::Group) {
                return Some(l.id);
            }
            l.parent.filter(|p| index(comp, *p).is_some_and(|pi| matches!(comp.layers[pi].kind, LayerKind::Group)))
        };
        let target = if i > 0 { group_of(&comp.layers[i - 1]) } else { None }.filter(|g| can_parent(comp, id, *g));
        let current = comp.layers[i].parent;
        let current_is_group = current.is_some_and(|p| index(comp, p).is_some_and(|pi| matches!(comp.layers[pi].kind, LayerKind::Group)));
        match target {
            Some(g) if current != Some(g) => {
                set_parent(comp, &[id], Some(g), t);
            }
            None if current_is_group => {
                // leaving the group: hand the layer to the group's own parent, like ungrouping just it
                let up = current.and_then(|g| index(comp, g)).and_then(|gi| comp.layers[gi].parent);
                set_parent(comp, &[id], up, t);
            }
            _ => {}
        }
    }
}

/// Wrap layers in a new Group placed at their common center, just above the topmost one.
/// Children keep their look; the group is returned.
pub fn group(comp: &mut Comp, ids: &[Uuid], t: f64, name: &str) -> Option<Uuid> {
    if ids.is_empty() {
        return None;
    }
    let worlds: Vec<World> = ids.iter().filter_map(|id| world(comp, *id, t)).collect();
    let (cx, cy) = (worlds.iter().map(|w| w.x).sum::<f64>() / worlds.len() as f64, worlds.iter().map(|w| w.y).sum::<f64>() / worlds.len() as f64);
    let top = ids.iter().filter_map(|id| index(comp, *id)).min()?;
    let start = ids.iter().filter_map(|id| index(comp, *id).map(|i| comp.layers[i].start)).fold(f64::MAX, f64::min);
    let end = ids.iter().filter_map(|id| index(comp, *id).map(|i| comp.layers[i].end)).fold(f64::MIN, f64::max);
    let gid = comp.add_layer(LayerKind::Group, name);
    let g = comp.layers.iter_mut().find(|l| l.id == gid)?;
    g.transform.x = Prop::new(cx);
    g.transform.y = Prop::new(cy);
    g.start = start;
    g.end = end;
    // the group goes where the topmost member was; members follow right below it
    let glayer = comp.layers.remove(0);
    comp.layers.insert(top, glayer);
    move_layers_to(comp, ids, top + 1);
    set_parent(comp, ids, Some(gid), t);
    Some(gid)
}

/// Remove a Group and hand its children back to the group's own parent, keeping their look.
pub fn ungroup(comp: &mut Comp, gid: Uuid, t: f64) {
    let children: Vec<Uuid> = comp.layers.iter().filter(|l| l.parent == Some(gid)).map(|l| l.id).collect();
    let up = index(comp, gid).and_then(|i| comp.layers[i].parent);
    set_parent(comp, &children, up, t);
    comp.layers.retain(|l| l.id != gid);
}

/// Depth in the group tree (for timeline indentation): only Group parents nest.
pub fn group_depth(comp: &Comp, id: Uuid) -> usize {
    let mut d = 0;
    let mut cur = index(comp, id).and_then(|i| comp.layers[i].parent);
    while let Some(c) = cur {
        let Some(i) = index(comp, c) else { break };
        if matches!(comp.layers[i].kind, LayerKind::Group) {
            d += 1;
        }
        if d > 32 {
            break;
        }
        cur = comp.layers[i].parent;
    }
    d
}

/// Add a marker at `t` (snapped to a frame), or remove the one already there. Returns true if added.
pub fn toggle_marker(markers: &mut Vec<Marker>, t: f64, fps: f64) -> bool {
    let t = (t * fps).round() / fps;
    let half = 0.5 / fps;
    if let Some(i) = markers.iter().position(|m| (m.t - t).abs() < half) {
        markers.remove(i);
        false
    } else {
        markers.push(Marker { t, label: String::new() });
        markers.sort_by(|a, b| a.t.total_cmp(&b.t));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::LayerKind;

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    fn comp_with(n: usize) -> (Comp, Vec<Uuid>) {
        let mut c = Comp::new("c", 1000, 1000, 30.0, 10.0);
        let ids = (0..n).map(|i| c.add_layer(LayerKind::Solid { color: [0; 3], width: 10, height: 10 }, &format!("L{i}"))).collect();
        (c, ids)
    }

    #[test]
    fn parenting_keeps_world_and_follows_parent() {
        let (mut c, ids) = comp_with(2);
        let (child, parent) = (ids[0], ids[1]);
        let i = c.layers.iter().position(|l| l.id == parent).unwrap();
        c.layers[i].transform.x = Prop::new(200.0);
        c.layers[i].transform.rotation = Prop::new(90.0);
        c.layers[i].transform.scale = Prop::new(200.0);
        let before = world(&c, child, 0.0).unwrap();
        assert_eq!(set_parent(&mut c, &[child], Some(parent), 0.0), 1);
        let after = world(&c, child, 0.0).unwrap();
        close(before.x, after.x);
        close(before.y, after.y);
        close(before.rot, after.rot);
        close(before.scale, after.scale);
        // moving the parent moves the child
        let i = c.layers.iter().position(|l| l.id == parent).unwrap();
        c.layers[i].transform.x = Prop::new(300.0);
        close(world(&c, child, 0.0).unwrap().x, after.x + 100.0);
        // unlinking keeps it in place too
        let w = world(&c, child, 0.0).unwrap();
        set_parent(&mut c, &[child], None, 0.0);
        let w2 = world(&c, child, 0.0).unwrap();
        close(w.x, w2.x);
        close(w.y, w2.y);
    }

    #[test]
    fn no_loops_and_multi_link() {
        let (mut c, ids) = comp_with(4);
        assert_eq!(set_parent(&mut c, &[ids[0], ids[1], ids[2]], Some(ids[3]), 0.0), 3);
        assert!(!can_parent(&c, ids[3], ids[0])); // 0 is a child of 3
        assert_eq!(set_parent(&mut c, &[ids[3]], Some(ids[0]), 0.0), 0);
        assert!(is_descendant(&c, ids[1], ids[3]));
    }

    #[test]
    fn groups_pass_opacity_nulls_do_not() {
        let (mut c, ids) = comp_with(2);
        let g = group(&mut c, &[ids[0], ids[1]], 0.0, "G").unwrap();
        let gi = c.layers.iter().position(|l| l.id == g).unwrap();
        assert_eq!(gi, 0);
        assert_eq!(group_depth(&c, ids[0]), 1);
        c.layers[gi].transform.opacity = Prop::new(50.0);
        close(world(&c, ids[0], 0.0).unwrap().opacity, 0.5);
        c.layers[gi].visible = false;
        assert!(!world(&c, ids[1], 0.0).unwrap().visible);
        ungroup(&mut c, g, 0.0);
        assert!(c.layers.iter().all(|l| l.parent.is_none()));
        let n = c.add_layer(LayerKind::Null, "N");
        set_parent(&mut c, &[ids[0]], Some(n), 0.0);
        let ni = c.layers.iter().position(|l| l.id == n).unwrap();
        c.layers[ni].transform.opacity = Prop::new(10.0);
        close(world(&c, ids[0], 0.0).unwrap().opacity, 1.0);
    }

    #[test]
    fn dragging_in_and_out_of_groups() {
        let (mut c, ids) = comp_with(3); // stack: L2 L1 L0
        let g = group(&mut c, &[ids[0], ids[1]], 0.0, "G").unwrap();
        let names = |c: &Comp| c.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&c), ["L2", "G", "L1", "L0"]);
        let w = world(&c, ids[0], 0.0).unwrap();
        // drag L0 to the top: it leaves the group and stays where it is on screen
        move_layers_to(&mut c, &[ids[0]], 0);
        regroup(&mut c, &[ids[0]], 0.0);
        assert_eq!(names(&c), ["L0", "L2", "G", "L1"]);
        assert_eq!(c.layers[0].parent, None);
        let w2 = world(&c, ids[0], 0.0).unwrap();
        close(w.x, w2.x);
        close(w.y, w2.y);
        // drag L2 right under G: it joins
        move_layers_to(&mut c, &[ids[2]], 3);
        regroup(&mut c, &[ids[2]], 0.0);
        assert_eq!(names(&c), ["L0", "G", "L2", "L1"]);
        assert_eq!(c.layers.iter().find(|l| l.id == ids[2]).unwrap().parent, Some(g));
        // a null link survives a drag that doesn't land in a group
        let n = c.add_layer(LayerKind::Null, "N");
        set_parent(&mut c, &[ids[0]], Some(n), 0.0);
        move_layers_to(&mut c, &[ids[0]], 0);
        regroup(&mut c, &[ids[0]], 0.0);
        assert_eq!(c.layers.iter().find(|l| l.id == ids[0]).unwrap().parent, Some(n));
    }

    #[test]
    fn reorder_and_markers() {
        let (mut c, ids) = comp_with(4); // stack: L3 L2 L1 L0
        move_layers_to(&mut c, &[ids[0], ids[1]], 0);
        let names: Vec<_> = c.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["L1", "L0", "L3", "L2"]);
        let mut m = Vec::new();
        assert!(toggle_marker(&mut m, 1.01, 30.0));
        assert!(toggle_marker(&mut m, 0.5, 30.0));
        assert_eq!(m[0].t, 0.5);
        assert!(!toggle_marker(&mut m, 1.0, 30.0));
        assert_eq!(m.len(), 1);
    }
}
