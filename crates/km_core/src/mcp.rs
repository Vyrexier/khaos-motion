//! MCP (Vault: 74 - MCP (AI control)): what an outside AI may ask the app to do. The relay
//! (`khaos-motion-mcp.exe`) answers `tools/list` from here; the app runs `tools/call`.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

pub const SERVER_NAME: &str = "khaos-motion";
/// Newest MCP revision we speak; an older one the client asks for is echoed back.
pub const PROTOCOL: &str = "2025-06-18";
pub const PROTOCOLS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// Where a running app says how to reach it (one per data folder; the newest window wins).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

pub fn endpoint_path() -> PathBuf {
    crate::settings::Settings::path().with_file_name("mcp.json")
}

pub const INSTRUCTIONS: &str = "Khaos Motion is a motion graphics editor (like After Effects). Call get_state first to see the open project, its layers (ids) and the playhead. \
Coordinates are comp pixels with (0,0) at the top left; Position is the layer's center. Times are in seconds. \
Every change shows live in the app and can be undone with undo. Use render_frame to look at the result. \
Never discard the user's work: if a project has unsaved changes, save it or ask the user before opening or creating another.";

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

const PROPERTY_DOC: &str = "x, y (position), scale, scale_y, rotation, opacity, start, end, name, text, size (text), color (text/solid, [r,g,b] or \"#rrggbb\"), blend (Normal, Add, Screen, Multiply, Overlay, Soft Light …), matte (null or {layer, mode: alpha|alpha_inverted|luma|luma_inverted}), three_d (bool), adjustment (bool: an adjustment layer, its effects change everything under it), motion_path (smooth curves the path through the position keys, straight undoes it), orient (bool: Auto-Orient along the path), z, rot_x, rot_y, zoom (3D / camera), focus, blur (camera depth of field: focus distance px, 0 = zoom; blur %), thickness (3D text/solid/image extrusion px), look_at (camera/light: layer id or null), shadow (light: shadow darkness %), font (text: an installed font name from list_fonts, a .ttf/.otf path, or null), visible, parent (layer id or null), \
a shape layer value as shape.<row name> (e.g. shape.Trim Paths › End, shape.Rectangle 1 › Width) or a particle value as particles.<name> (particles.Birth rate); get_state lists them, or an effect value as fx.<index>.<param name> (e.g. fx.0.Blurriness, fx.1.Color) and fx.<index>.enabled";

/// Extra tools the phone app answers: look at its screen and touch it (MCP over USB / Wi-Fi).
pub fn phone_tools() -> Value {
    let xy = json!({ "type": "array", "items": {"type":"number"}, "description": "[x, y] in the screenshot's pixels" });
    json!([
        { "name": "screenshot", "description": "A picture of the phone app's screen as it is now. Its pixel coordinates are what tap, hold and drag take.", "inputSchema": obj(json!({}), &[]) },
        { "name": "tap", "description": "Tap the phone screen at x, y (screenshot pixels).", "inputSchema": obj(json!({ "x": {"type":"number"}, "y": {"type":"number"} }), &["x","y"]) },
        { "name": "hold", "description": "Press and hold at x, y for ms (default 700): menus, lifting things.", "inputSchema": obj(json!({ "x": {"type":"number"}, "y": {"type":"number"}, "ms": {"type":"number"} }), &["x","y"]) },
        { "name": "back", "description": "Press the phone's Back: closes the thing on top, then leaves the screen.", "inputSchema": obj(json!({}), &[]) },
        { "name": "drag", "description": "Drag from one point to another over ms (default 400), first holding still for hold_ms (to lift an effect or a layer).", "inputSchema": obj(json!({ "from": xy, "to": xy, "ms": {"type":"number"}, "hold_ms": {"type":"number"} }), &["from","to"]) },
    ])
}

/// The tools, in MCP `tools/list` form.
pub fn tools() -> Value {
    let id = json!({ "type": "string", "description": "layer id from get_state" });
    let ease = json!({ "type": "string", "enum": ["linear", "easy", "ease_in", "ease_out", "hold"], "description": "keyframe easing (default linear)" });
    let value = json!({ "description": "number, text, [r,g,b], \"#rrggbb\", bool or layer id, depending on the property" });
    json!([
        { "name": "get_state", "description": "The open project: comp size/fps/duration, playhead, selection, and every layer (id, type, time span, parent, transform at the playhead, effects). Call this first.",
          "inputSchema": obj(json!({}), &[]) },
        { "name": "list_effects", "description": "Every effect that can be added, with its params (range, unit, choices). Param names are used by add_effect and set_property (fx.<index>.<param>).",
          "inputSchema": obj(json!({}), &[]) },
        { "name": "list_fonts", "description": "Fonts installed on this computer (names for set_property font). query filters by name.",
          "inputSchema": obj(json!({ "query": {"type":"string"} }), &[]) },
        { "name": "new_project", "description": "Create and open a new project (fails if the open one has unsaved changes).",
          "inputSchema": obj(json!({ "name": {"type":"string"}, "width": {"type":"integer","default":1080}, "height": {"type":"integer","default":1920},
              "fps": {"type":"number","default":30}, "duration": {"type":"number","description":"seconds","default":10}, "background": {"description":"[r,g,b] or #rrggbb"} }), &["name"]) },
        { "name": "open_project", "description": "Open a .kmo project file (fails if the open one has unsaved changes).",
          "inputSchema": obj(json!({ "path": {"type":"string"} }), &["path"]) },
        { "name": "save_project", "description": "Save the project. path is needed the first time (must end in .kmo).",
          "inputSchema": obj(json!({ "path": {"type":"string"} }), &[]) },
        { "name": "add_layer", "description": "Add a layer on top. type text: text, size, color. solid: color, width, height (default comp size). media: path to a picture, video, sound or 3D model (.glb, .gltf, .obj) file. null and group need nothing. Returns the new layer id.",
          "inputSchema": obj(json!({ "type": {"type":"string","enum":["text","solid","media","null","group","camera","shape","light","shape_layer","particles"]}, "shape": {"type":"string","description":"shape (3D): cube, sphere, plane, cylinder, cone; shape_layer (2D vector): rectangle, ellipse, star, polygon"}, "stroke": {"description":"shape_layer: stroke color [r,g,b] or #rrggbb"}, "stroke_width": {"type":"number"}, "fill": {"type":"boolean","description":"shape_layer: false = stroke only"}, "material": {"type":"string","description":"shape layers: lit, toon, unlit"}, "light": {"type":"string","description":"light layers: point, spot, directional, ambient"}, "intensity": {"type":"number","description":"light layers, %"}, "cone": {"type":"number","description":"spot lights, degrees"}, "name": {"type":"string"},
              "text": {"type":"string"}, "size": {"description":"text: font size in px; shape: [width, height, depth] px"}, "color": {"description":"[r,g,b] or #rrggbb"}, "width": {"type":"integer"}, "height": {"type":"integer"},
              "path": {"type":"string"}, "start": {"type":"number"}, "end": {"type":"number"}, "x": {"type":"number"}, "y": {"type":"number"} }), &["type"]) },
        { "name": "delete_layers", "description": "Delete layers by id.", "inputSchema": obj(json!({ "ids": {"type":"array","items":{"type":"string"}} }), &["ids"]) },
        { "name": "precompose", "description": "Move layers into a new comp and put one comp layer in their place (AE Pre-compose). Returns the new comp layer's id.",
          "inputSchema": obj(json!({ "ids": {"type":"array","items":{"type":"string"}} }), &["ids"]) },
        { "name": "open_comp", "description": "Show another comp of the project (by id or name from get_state) in the app; the other tools then work on it.",
          "inputSchema": obj(json!({ "comp": {"type":"string"} }), &["comp"]) },
        { "name": "select_layers", "description": "Select layers in the app (first is primary), so the user sees them in Properties.", "inputSchema": obj(json!({ "ids": {"type":"array","items":{"type":"string"}} }), &["ids"]) },
        { "name": "set_property", "description": format!("Set a property. With time it sets a keyframe there (starting animation); without time it sets the static value (or the key at the playhead if animated). Properties: {PROPERTY_DOC}"),
          "inputSchema": obj(json!({ "layer": id, "property": {"type":"string"}, "value": value, "time": {"type":"number"}, "ease": ease }), &["layer","property","value"]) },
        { "name": "set_keyframes", "description": "Replace all keyframes of a number property (same names as set_property; a color takes [r,g,b] values). An empty list removes the animation and keeps the current value.",
          "inputSchema": obj(json!({ "layer": id, "property": {"type":"string"},
              "keys": {"type":"array","items": obj(json!({ "time": {"type":"number"}, "value": value, "ease": ease }), &["time","value"])} }), &["layer","property","keys"]) },
        { "name": "set_expression", "description": "Give a number property an AE-style expression in Luau (same names as set_property), run on top of its keyed value every frame. Helpers: time, value, wiggle(freq, amp [, octaves, amp_mult, t]), loopOut/loopIn(\"cycle\"|\"pingpong\"|\"offset\"), valueAtTime(t), random(...), noise(x), linear/ease/easeIn/easeOut(t, tMin, tMax, a, b), clamp, math.*. One line needs no return; a script ends with return. An empty expression removes it. Returns the value at the playhead or the error.",
          "inputSchema": obj(json!({ "layer": id, "property": {"type":"string"}, "expression": {"type":"string"}, "enabled": {"type":"boolean"} }), &["layer","property","expression"]) },
        { "name": "add_effect", "description": "Add an effect at the bottom of a layer's stack (effects run top to bottom). params: {\"param name\": value}. Returns its index.",
          "inputSchema": obj(json!({ "layer": id, "effect": {"type":"string","description":"effect name from list_effects"}, "params": {"type":"object"} }), &["layer","effect"]) },
        { "name": "update_effect", "description": "Turn an effect on/off or move it to another place in the stack.",
          "inputSchema": obj(json!({ "layer": id, "index": {"type":"integer"}, "enabled": {"type":"boolean"}, "move_to": {"type":"integer"} }), &["layer","index"]) },
        { "name": "remove_effect", "description": "Remove an effect from a layer.", "inputSchema": obj(json!({ "layer": id, "index": {"type":"integer"} }), &["layer","index"]) },
        { "name": "get_layer_json", "description": "The full layer as JSON (masks, markers, keyframes with bezier handles, text path …).", "inputSchema": obj(json!({ "layer": id }), &["layer"]) },
        { "name": "patch_layer_json", "description": "Merge-patch a layer's JSON (RFC 7396) for anything the other tools don't cover. The id can't change; the result must still be a valid layer.",
          "inputSchema": obj(json!({ "layer": id, "patch": {"type":"object"} }), &["layer","patch"]) },
        { "name": "render_frame", "description": "Render the comp at a time and return it as a PNG picture.",
          "inputSchema": obj(json!({ "time": {"type":"number","description":"seconds (default: playhead)"}, "max_size": {"type":"integer","default":768,"description":"longest side in pixels"} }), &[]) },
        { "name": "export_video", "description": "Add the comp's work area to the Render Queue and start it. Returns at once; the file appears when the render finishes.",
          "inputSchema": obj(json!({ "path": {"type":"string","description":"output file (.mp4, .mov, .mkv)"}, "preset": {"type":"string","description":"built-in preset name (default: Shorts / TikTok / Reels (H.264))"} }), &["path"]) },
        { "name": "set_time", "description": "Move the playhead.", "inputSchema": obj(json!({ "time": {"type":"number"} }), &["time"]) },
        { "name": "undo", "description": "Undo the last change.", "inputSchema": obj(json!({}), &[]) },
        { "name": "redo", "description": "Redo.", "inputSchema": obj(json!({}), &[]) },
    ])
}

/// The relay's answer to `initialize`.
pub fn initialize_result(asked: Option<&str>) -> Value {
    let version = asked.filter(|v| PROTOCOLS.contains(v)).unwrap_or(PROTOCOL);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": {} },
        "serverInfo": { "name": SERVER_NAME, "title": crate::APP_NAME, "version": crate::APP_VERSION },
        "instructions": INSTRUCTIONS,
    })
}

/// Standard base64 (for PNG pictures in tool results).
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(T[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// RFC 7396 JSON merge patch.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = json!({});
    }
    let t = target.as_object_mut().expect("object");
    for (k, v) in p {
        if v.is_null() {
            t.remove(k);
        } else {
            merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_and_patch() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        let mut v = json!({"a": 1, "b": {"c": 2, "d": 3}});
        merge_patch(&mut v, &json!({"b": {"c": null, "e": 4}, "f": [1]}));
        assert_eq!(v, json!({"a": 1, "b": {"d": 3, "e": 4}, "f": [1]}));
    }

    #[test]
    fn tools_have_names_and_schemas() {
        let t = tools();
        let list = t.as_array().unwrap();
        assert!(list.len() >= 15);
        for tool in list {
            assert!(
                tool["name"].is_string() && tool["inputSchema"]["type"] == "object",
                "{tool}"
            );
        }
        assert_eq!(
            initialize_result(Some("2024-11-05"))["protocolVersion"],
            "2024-11-05"
        );
        assert_eq!(
            initialize_result(Some("1999-01-01"))["protocolVersion"],
            PROTOCOL
        );
    }
}
