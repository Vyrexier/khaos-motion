//! Writes a demo project for trying the editor: `cargo run -p km_core --example make_demo -- out.kmo`
use km_core::anim::{Ease, Key};
use km_core::project::{Comp, LayerKind, Project};

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "demo.kmo".into());
    let mut comp = Comp::new("Final Boss", 1080, 1920, 30.0, 6.0);
    comp.background = [0x2B, 0x21, 0x1B];
    let mut p = Project::new("The Final Boss Cockroach", comp);
    let c = p.comp_mut();
    c.add_layer(LayerKind::Solid { color: [0x3A, 0x2B, 0x21], width: 1080, height: 640 }, "Floor");
    c.layers[0].transform.y.v = 1600.0;
    let title = c.add_layer(LayerKind::Text { text: "FINAL BOSS".into(), size: 150.0, color: [255, 255, 255] }, "Title");
    let layer = c.layers.iter_mut().find(|l| l.id == title).unwrap();
    let y = &mut layer.transform.y;
    y.keys = vec![Key::new(0.2, 1700.0), Key::new(2.5, 420.0), Key::new(5.4, 1500.0)];
    Ease::Easy.apply(&mut y.keys[0]);
    y.keys[0].o.y = 0.0;
    y.keys[1].i = km_core::anim::Handle { x: 0.6, y: 1.25 }; // overshoot
    Ease::EaseOut.apply(&mut y.keys[1]);
    let s = &mut layer.transform.scale;
    s.keys = vec![Key::new(0.2, 60.0), Key::new(2.5, 112.0)];
    // the channel logo as an image layer, so the GPU path and image decoding get exercised
    let logo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/khaos-k.png");
    if let Ok(logo) = logo.canonicalize() {
        let media = p.import(logo);
        let c = p.comp_mut();
        let id = c.add_layer(LayerKind::Media { media }, "khaos-k.png");
        let l = c.layers.iter_mut().find(|l| l.id == id).unwrap();
        l.transform.y.v = 640.0;
        l.transform.scale.v = 500.0;
        l.transform.rotation.keys = vec![Key::new(0.0, -8.0), Key::new(3.0, 8.0)];
    }
    km_core::file::save(&p, std::path::Path::new(&out), None).expect("save demo");
    println!("wrote {out}");
}
