//! Undo and redo: the steps kept, and a short name for what each one changed ("Position · Mid"),
//! shown when it is taken back or put back.
use super::EditState;
use km_core::project::{Comp, Layer, LayerKind, Project};
use uuid::Uuid;

/// Keep `before` as an undo step.
pub(super) fn keep(st: &mut EditState, before: Project) {
    st.undo.push(before);
    if st.undo.len() > 200 {
        st.undo.remove(0);
    }
    st.redo.clear();
}

/// Keep `project` as an undo step before a change made outside the editor (the AI tools).
pub(crate) fn remember(st: &mut EditState, project: &Project) {
    keep(st, project.clone());
    st.typed_in = None;
}

/// One step back, or forward again with `redo`: what it changed, or None when there is no step.
/// The editor shows the comp the change is in.
pub(crate) fn step(project: &mut Project, st: &mut EditState, redo: bool) -> Option<String> {
    let next = if redo { st.redo.pop() } else { st.undo.pop() }?;
    let now = std::mem::replace(project, next);
    let here = now.active_comp;
    let (what, comp) = if redo { describe(&now, project) } else { describe(project, &now) };
    let has = |id: &Uuid| project.comps.iter().any(|c| c.id == *id);
    if let Some(id) = comp.filter(has).or(Some(here).filter(has)) {
        project.active_comp = id;
    }
    if project.active_comp != here {
        st.comp_stack.clear();
        st.pps = 0.0;
    }
    if redo { st.undo.push(now) } else { st.redo.push(now) }
    st.typed_in = None;
    Some(what)
}

/// What changed from `a` to `b`, and the comp it is in.
fn describe(a: &Project, b: &Project) -> (String, Option<Uuid>) {
    let changed = b.comps.iter().find_map(|cb| a.comps.iter().find(|ca| ca.id == cb.id && *ca != cb).map(|ca| (ca, cb)));
    let id = changed.map(|(_, cb)| cb.id);
    if b.comps.len() > a.comps.len() {
        return ("Pre-compose".into(), id);
    }
    match changed {
        Some((ca, cb)) => (comp_change(ca, cb), id),
        None if a.media != b.media => ("Replace file".into(), None),
        None if a.name != b.name => ("Project name".into(), None),
        None => ("Change".into(), None),
    }
}

fn comp_change(a: &Comp, b: &Comp) -> String {
    let missing = |from: &Comp, other: &Comp| -> Vec<String> { from.layers.iter().filter(|l| !other.layers.iter().any(|o| o.id == l.id)).map(|l| l.name.clone()).collect() };
    let named = |verb: &str, names: Vec<String>| if let [one] = &names[..] { format!("{verb} {one}") } else { format!("{verb} {} layers", names.len()) };
    let (added, gone) = (missing(b, a), missing(a, b));
    if !added.is_empty() {
        return named("Added", added);
    }
    if !gone.is_empty() {
        return named("Deleted", gone);
    }
    let pairs: Vec<(&Layer, &Layer)> = b.layers.iter().filter_map(|lb| a.layers.iter().find(|la| la.id == lb.id && *la != lb).map(|la| (la, lb))).collect();
    match &pairs[..] {
        [] if a.layers != b.layers => "Layer order".into(),
        [] if a.markers != b.markers => "Marker".into(),
        [] if (a.work_start, a.work_end) != (b.work_start, b.work_end) => "Work area".into(),
        [] => "Composition settings".into(),
        [(la, lb)] => format!("{} · {}", layer_change(la, lb), lb.name),
        [(la, lb), ..] => format!("{} · {} layers", layer_change(la, lb), pairs.len()),
    }
}

fn layer_change(a: &Layer, b: &Layer) -> String {
    // a moved layer carries its keyframes along, so its place in time comes first
    if (a.start, a.end) != (b.start, b.end) {
        return "Timing".into();
    }
    let extra = |x: &Layer, y: &Layer| x.effects.iter().find(|e| !y.effects.iter().any(|o| o.id == e.id)).map(|e| e.kind.name());
    if let Some(n) = extra(b, a) {
        return format!("Added {n}");
    }
    if let Some(n) = extra(a, b) {
        return format!("Removed {n}");
    }
    if a.effects != b.effects {
        return a.effects.iter().zip(&b.effects).find(|(x, y)| x.id == y.id && x != y).map_or("Effect order", |(_, y)| y.kind.name()).into();
    }
    let (mut ta, mut tb) = (a.transform.clone(), b.transform.clone());
    for ((name, _, pa), (_, _, pb)) in ta.props_mut().into_iter().zip(tb.props_mut()) {
        if pa != pb {
            let name = name.trim_end_matches(" X").trim_end_matches(" Y");
            return if pa.keys.len() == pb.keys.len() { name.into() } else { format!("{name} keyframe") };
        }
    }
    match b {
        _ if a.name != b.name => "Name",
        _ if a.transform != b.transform => "Motion path",
        _ if a.masks != b.masks => "Mask",
        _ if a.three != b.three => "3D",
        _ if a.markers != b.markers => "Marker",
        _ if a.visible != b.visible => "Visibility",
        _ if a.locked != b.locked => "Lock",
        _ if a.audio_on != b.audio_on || a.audio_levels != b.audio_levels => "Sound",
        _ if a.parent != b.parent => "Parent",
        _ if a.blend != b.blend => "Blend mode",
        _ if a.matte != b.matte => "Track matte",
        _ if a.time_remap != b.time_remap || a.frame_blend != b.frame_blend => "Speed",
        _ if a.sliders != b.sliders => "Slider",
        Layer { kind: LayerKind::Text { .. }, .. } => "Text",
        Layer { kind: LayerKind::Vector(_), .. } => "Shape",
        _ => "Change",
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_all_the_way_back_and_forward_and_say_what_changed() {
        let mut p = Project::new("p", Comp::new("Main", 100, 100, 30.0, 10.0));
        let mut st = EditState::default();
        let id = p.comp_mut().add_layer(LayerKind::Null, "Mid");
        let edits: [fn(&mut Layer); 4] = [
            |l| l.transform.x.v = 5.0,
            |l| l.transform.y.toggle_key(1.0),
            |l| l.effects.push(km_core::fx::Effect::new(km_core::fx::EffectKind::Glow)),
            |l| l.shift_time(1.0),
        ];
        let mut states = vec![p.clone()];
        for e in edits {
            remember(&mut st, &p);
            e(p.comp_mut().layers.iter_mut().find(|l| l.id == id).unwrap());
            states.push(p.clone());
        }
        remember(&mut st, &p);
        p.comp_mut().layers.clear();
        states.push(p.clone());

        let names = ["Position · Mid", "Position keyframe · Mid", "Added Glow · Mid", "Timing · Mid", "Deleted Mid"];
        for i in (0..5).rev() {
            assert_eq!(step(&mut p, &mut st, false).as_deref(), Some(names[i]));
            assert!(p == states[i]);
        }
        assert_eq!(step(&mut p, &mut st, false), None);
        for i in 0..5 {
            assert_eq!(step(&mut p, &mut st, true).as_deref(), Some(names[i]));
            assert!(p == states[i + 1]);
        }
        assert_eq!(step(&mut p, &mut st, true), None);
    }

    #[test]
    fn a_step_shows_the_comp_it_changed() {
        let mut p = Project::new("p", Comp::new("Main", 100, 100, 30.0, 10.0));
        let mut st = EditState::default();
        let id = p.comp_mut().add_layer(LayerKind::Null, "a");
        remember(&mut st, &p);
        let outer = p.precompose(&[id]).unwrap();
        let main = p.active_comp;
        let LayerKind::Comp { comp: inner } = p.comp().layers.iter().find(|l| l.id == outer).unwrap().kind else { panic!() };
        super::super::enter_comp(&mut p, &mut st, inner);
        remember(&mut st, &p);
        p.comp_mut().layers[0].transform.x.v = 9.0;
        super::super::exit_comp(&mut p, &mut st);
        // changed inside the pre-comp, undone from Main: the pre-comp opens
        assert_eq!(step(&mut p, &mut st, false).as_deref(), Some("Position · a"));
        assert_eq!(p.active_comp, inner);
        // and taking the pre-comp itself back leaves it
        assert_eq!(step(&mut p, &mut st, false).as_deref(), Some("Pre-compose"));
        assert_eq!(p.active_comp, main);
    }
}
