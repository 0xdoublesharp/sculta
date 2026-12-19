//! Edits append to the embedded binary. Mesh, image and existing skin data
//! never make a round trip through the static PolyMesh importer.
use super::{array, index, Asset, Result};
use serde_json::{json, Value};

const MAX: usize = 256 * 1024 * 1024;

fn word(buf: &[u8], i: usize) -> Result<usize> {
    let bytes = buf.get(i..i + 4).ok_or("truncated GLB")?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four bytes")) as usize)
}
pub(super) fn chunk<'a>(buf: &'a [u8], offset: usize, kind: &[u8]) -> Result<&'a [u8]> {
    let size = word(buf, offset)?;
    if !size.is_multiple_of(4) || buf.get(offset + 4..offset + 8) != Some(kind) {
        return Err("invalid GLB chunk".into());
    }
    buf.get(offset + 8..offset + 8 + size)
        .ok_or_else(|| "truncated GLB chunk".into())
}
fn pad(buf: &mut Vec<u8>, byte: u8) {
    buf.resize(buf.len().next_multiple_of(4), byte);
}

impl Asset {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX
            || !bytes.starts_with(b"glTF")
            || word(bytes, 4)? != 2
            || word(bytes, 8)? != bytes.len()
        {
            return Err("expected a GLB 2.0 up to 256 MiB".into());
        }
        let head = chunk(bytes, 12, b"JSON")?;
        let bin = chunk(bytes, 20 + head.len(), b"BIN\0")?;
        let doc: Value = serde_json::from_slice(head).map_err(|e| e.to_string())?;
        let len = index(&doc["buffers"][0]["byteLength"])?;
        if doc["asset"]["version"] != "2.0"
            || array(&doc, "buffers")?.len() != 1
            || doc["buffers"][0].get("uri").is_some()
            || len.next_multiple_of(4) != bin.len()
            || head.len() + bin.len() + 28 != bytes.len()
        {
            return Err("expected one self-contained GLB buffer".into());
        }
        for key in ["accessors", "bufferViews", "meshes", "nodes", "scenes"] {
            array(&doc, key)?;
        }
        let count = array(&doc, "accessors")?.len();
        for mesh in array(&doc, "meshes")? {
            let primitives = array(mesh, "primitives")?;
            if primitives.is_empty() {
                return Err("mesh has no primitives".into());
            }
            for p in primitives {
                let attrs = p["attributes"]
                    .as_object()
                    .filter(|a| !a.is_empty())
                    .ok_or("expected a primitive with mesh attributes")?;
                for attr in attrs.values().chain(p.get("indices")) {
                    if index(attr)? >= count {
                        return Err("primitive refers to an unknown accessor".into());
                    }
                }
            }
        }
        for key in [
            "images",
            "skins",
            "animations",
            "textures",
            "samplers",
            "materials",
            "cameras",
        ] {
            if doc.get(key).is_some() {
                array(&doc, key)?;
            }
        }
        if doc["images"]
            .as_array()
            .is_some_and(|images| images.iter().any(|v| v.get("uri").is_some()))
        {
            return Err("use embedded GLB images".into());
        }
        if doc["extensionsRequired"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            return Err("export without required glTF extensions first".into());
        }
        if !doc["asset"]["extras"].is_null() && !doc["asset"]["extras"].is_object() {
            return Err("expected asset.extras to be an object".into());
        }
        let model = Self {
            doc,
            bin: bin[..len].to_vec(),
        };
        for view in array(&model.doc, "bufferViews")? {
            if view["buffer"] != 0
                || index(&view["byteLength"])? + optional(view, "byteOffset", 0)? > len
            {
                return Err("buffer view outside embedded data".into());
            }
        }
        Ok(model)
    }

    pub(super) fn encode(mut self) -> Result<Vec<u8>> {
        self.doc["buffers"][0]["byteLength"] = json!(self.bin.len());
        let mut head = serde_json::to_vec(&self.doc).map_err(|e| e.to_string())?;
        pad(&mut head, b' ');
        pad(&mut self.bin, 0);
        let len = 28 + head.len() + self.bin.len();
        if len > MAX {
            return Err("combined asset exceeds 256 MiB".into());
        }
        let mut out = Vec::with_capacity(len);
        out.extend(b"glTF");
        for n in [2, len, head.len()] {
            out.extend((n as u32).to_le_bytes());
        }
        out.extend(b"JSON");
        out.extend(head);
        out.extend((self.bin.len() as u32).to_le_bytes());
        out.extend(b"BIN\0");
        out.extend(self.bin);
        Ok(out)
    }

    pub(super) fn push(&mut self, key: &str, value: Value) -> usize {
        if self.doc[key].is_null() {
            self.doc[key] = json!([]);
        }
        let a = self.doc[key]
            .as_array_mut()
            .expect("validated document array");
        a.push(value);
        a.len() - 1
    }

    pub(super) fn data(
        &mut self,
        kind: &str,
        component: u32,
        count: usize,
        src: impl IntoIterator<Item = u8>,
    ) -> usize {
        pad(&mut self.bin, 0);
        let offset = self.bin.len();
        self.bin.extend(src);
        let view = self.push(
            "bufferViews",
            json!({"buffer":0,"byteOffset":offset,"byteLength":self.bin.len()-offset}),
        );
        self.push(
            "accessors",
            json!({"bufferView":view,"componentType":component,"count":count,"type":kind}),
        )
    }

    pub(super) fn floats(&mut self, kind: &str, values: &[f32]) -> usize {
        let width = match kind {
            "MAT4" => 16,
            "VEC4" => 4,
            "VEC3" => 3,
            _ => 1,
        };
        self.data(
            kind,
            5126,
            values.len() / width,
            values.iter().flat_map(|v| v.to_le_bytes()),
        )
    }

    /// Decode a bounded accessor with its own offset and interleaved stride.
    pub(super) fn rows(
        &self,
        id: &Value,
        kind: &str,
        width: usize,
        types: &[usize],
    ) -> Result<(usize, impl Iterator<Item = &[u8]>)> {
        let acc = &self.doc["accessors"][index(id)?];
        let view = &self.doc["bufferViews"][index(&acc["bufferView"])?];
        let ty = index(&acc["componentType"])?;
        if acc["type"] != kind || !types.contains(&ty) || acc.get("sparse").is_some() {
            return Err(format!("expected dense {kind} accessor, got {id}"));
        }
        let size = width
            * match ty {
                5121 => 1,
                5123 => 2,
                _ => 4,
            };
        let count = index(&acc["count"])?;
        let stride = optional(view, "byteStride", size)?;
        let begin = optional(view, "byteOffset", 0)?;
        let off = optional(acc, "byteOffset", 0)?;
        let len = index(&view["byteLength"])?;
        let end_in_view = count
            .checked_sub(1)
            .and_then(|n| n.checked_mul(stride))
            .and_then(|span| off.checked_add(span))
            .and_then(|end| end.checked_add(size));
        if count == 0
            || stride < size
            || stride > 252
            || count > 4_000_000
            || end_in_view.is_none_or(|end| end > len)
        {
            return Err("invalid accessor range, stride or count".into());
        }
        let span = &self.bin[begin + off..begin + len];
        Ok((ty, span.chunks(stride).take(count).map(move |v| &v[..size])))
    }
    pub(super) fn read_floats(&self, id: &Value, kind: &str, width: usize) -> Result<Vec<f32>> {
        let (_, rows) = self.rows(id, kind, width, &[5126])?;
        let values: Vec<_> = rows
            .flat_map(|r| r.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes))
            .collect();
        if values.iter().any(|v| !v.is_finite()) {
            return Err("non-finite float in GLB".into());
        }
        Ok(values)
    }
}
pub(super) fn optional(o: &Value, key: &str, fallback: usize) -> Result<usize> {
    o.get(key).map_or(Ok(fallback), index)
}
