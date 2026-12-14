use serde_json::{json, Value};

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn list(items: Value) -> Value {
    json!({"type":"array","items":items})
}
fn source() -> Value {
    json!({"oneOf":[{"type":"string","description":"Self-contained .glb path"},
        object(json!({"recipe":{"type":"object","description":"Humanoid recipe as in character_build"}}),&["recipe"]),
        object(json!({"pipe":{"type":"string","description":"Static Sculta-Pipe source, metres Z up. No file imports."}}),&["pipe"])]})
}
fn events() -> Value {
    list(object(
        json!({"at":{"type":"number"},"name":{"type":"string"},"data":{}}),
        &["at", "name"],
    ))
}
fn vector() -> Value {
    json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}})
}

pub fn asset_schema() -> Value {
    let name = json!({"type":"string"});
    let num = json!({"type":"number"});
    let joint = object(
        json!({"name":name,"parent":name,"position":vector()}),
        &["name", "position"],
    );
    let rig = object(
        json!({"template":{"enum":["humanoid","quadruped","winged"]},"joints":list(joint),
        "overrides":{"type":"object","additionalProperties":vector(),"description":"Joint positions normalized to the mesh bounds, glTF XYZ"},
        "iterations":{"type":"integer","minimum":0,"maximum":24}}),
        &[],
    );
    let transfer = object(
        json!({"source":source(),"clip":name,"name":name,
        "map":{"type":"object","additionalProperties":name,"description":"Source joint to target joint. Defaults to shared names."},
        "translation":name,"scale":num,"fps":{"type":"integer"}}),
        &["source", "clip", "name"],
    );
    object(
        json!({"source":source(),"rig":rig,"motions":list(motion()),"retarget":list(transfer),"glb":name}),
        &["source"],
    )
}

pub fn sequence_schema() -> Value {
    let name = json!({"type":"string"});
    let num = json!({"type":"number"});
    let cue = object(
        json!({"at":num,"clip":name,"speed":num,"loop":{"type":"boolean"},"blend":num,"offset":num}),
        &["at", "clip"],
    );
    let key = object(
        json!({"at":num,"position":vector(),"rotation":vector()}),
        &["at", "position"],
    );
    let actor = object(
        json!({"id":name,"source":source(),"path":list(key),"scale":num,"cues":list(cue)}),
        &["id", "source"],
    );
    let shot = object(
        json!({"at":num,"position":vector(),"target":vector(),"cut":{"type":"boolean"}}),
        &["at", "position", "target"],
    );
    let camera = object(json!({"keys":list(shot),"fov":num}), &["keys"]);
    object(
        json!({"name":name,"duration":num,"fps":{"type":"integer"},"events":events(),"actors":list(actor),"camera":camera,"glb":name}),
        &["name", "duration", "actors"],
    )
}

fn motion() -> Value {
    let name = json!({"type":"string"});
    let num = json!({"type":"number"});
    let track = object(
        json!({"node":name,"path":{"enum":["rotation","translation","scale","weights"]},
        "keys":{"type":"array","items":list(num.clone()),"description":"[seconds, ...values] at zero through duration. Rotation XYZ degree offsets, translation metre offsets, absolute scale or morph weights."},
        "step":{"type":"boolean"}}),
        &["node", "path", "keys"],
    );
    object(
        json!({"name":name,"duration":num,"loop":{"type":"boolean"},"events":events(),"tracks":list(track)}),
        &["name", "duration", "tracks"],
    )
}

pub fn prop_schema() -> Value {
    let name = json!({"type":"string","pattern":"^[A-Za-z][A-Za-z0-9_]{0,62}$","description":"Unique identifier. Double underscores reserved."});
    let part = object(
        json!({"name":name,"parent":name,
        "pipe":{"type":"string","description":"Local geometry around this part's pivot. Metres Z up. No file imports."},
        "pivot":vector(),"rotation":vector(),"collision":{"enum":["box","cylinder"]}}),
        &["name", "pipe"],
    );
    let socket = object(
        json!({"name":name,"parent":name,"position":vector(),"rotation":vector()}),
        &["name", "parent", "position"],
    );
    let placement = object(
        json!({"name":name,"position":vector(),"rotation":vector()}),
        &["name", "position"],
    );
    let job = object(
        json!({"name":name,"parts":list(part),"sockets":list(socket),"motions":list(motion()),
        "placements":list(placement),"lod_ratio":{"type":"number","minimum":0.05,"exclusiveMaximum":1},
        "glb":{"type":"string","description":"Write .glb, .prop.json and optional .lod1.glb. Omit to inspect."}}),
        &["name", "parts"],
    );
    object(json!({"jobs":list(job)}), &["jobs"])
}
