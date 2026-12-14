use super::*;
use base64::prelude::*;
use sha2::{Digest, Sha256};

pub(super) struct Verified {
    proof: i64,
    side: String,
    digest: String,
    generation: (i64, u64),
    data: Vec<u8>,
}

pub(super) fn checksum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(in crate::daemon) fn decode(data: &str) -> CallResult<Vec<u8>> {
    if data.len() > 400 * 1024 {
        return Err(invalid());
    }
    let bytes = BASE64_STANDARD.decode(data).map_err(|_| invalid())?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(&bytes))
        .read_info()
        .map_err(|_| invalid())?;
    let info = reader.info();
    if info.width > 4096 || info.height > 4096 || info.animation_control.is_some() {
        return Err(invalid());
    }
    let size = reader
        .output_buffer_size()
        .filter(|n| *n <= 32 * 1024 * 1024)
        .ok_or_else(invalid)?;
    reader
        .next_frame(&mut vec![0; size])
        .map_err(|_| invalid())?;
    reader.finish().map_err(|_| invalid())?;
    Ok(bytes)
}

fn valid(c: &Check, owner: bool, images: bool) -> bool {
    let present = |s: &Option<String>| s.as_deref().is_some_and(|s| bounded(s, 4096));
    if !bounded(&c.scenario, 64)
        || !c
            .scenario
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        || !bounded(&c.title, 180)
        || !bounded(&c.steps, 2048)
        || c.base.as_deref().is_some_and(|s| !sha(s))
        || !matches!(c.kind.as_str(), "ui" | "api" | "manual")
        || (images && c.kind != "ui")
        || [&c.before, &c.after, &c.data, &c.input, &c.output, &c.reason]
            .iter()
            .any(|s| s.is_some() && !present(s))
        || json!(c).to_string().len() > 16 * 1024
    {
        return false;
    }
    match c.result.as_str() {
        "blocked" | "untested" => !images && present(&c.reason),
        "passed" | "failed" => match c.kind.as_str() {
            "ui" => {
                present(&c.before)
                    && present(&c.after)
                    && present(&c.data)
                    && c.base.is_some()
                    && (owner || images)
            }
            "api" => present(&c.input) && present(&c.output),
            _ => owner && present(&c.after) && !images,
        },
        _ => false,
    }
}

impl Proofs {
    pub(super) fn record(
        &self,
        v: &View,
        r: &mut ProofOperation,
        check: Check,
        images: Option<[String; 2]>,
        role: &str,
    ) -> CallResult<Value> {
        if !valid(&check, role == "owner", images.is_some()) {
            return Err(invalid());
        }
        if v.current.len() >= 12
            && !v
                .current
                .iter()
                .any(|p| p.observation.check.scenario == check.scenario)
        {
            return Ok(state("full"));
        }
        let files = match images {
            Some([a, b]) => Some([decode(&a)?, decode(&b)?]),
            None => None,
        };
        let images = files.as_ref().map(|pair| {
            pair.each_ref().map(|bytes| ImageInfo {
                bytes: bytes.len(),
                digest: checksum(bytes),
            })
        });
        let observation = Observation {
            check,
            images,
            role: role.into(),
            author: r.actor.clone(),
            at: r.recorded.clone(),
        };
        self.db.snapshot(true, || {
            let id = self
                .db
                .save_proof(&v.pull, &v.remote.head, &observation, files.as_ref())?;
            r.subject = Some(id.to_string());
            self.db.reserve_proof(r)?;
            self.outcome(r)
        })
    }

    pub(super) fn file(&self, k: &Pull, r: &Request) -> CallResult<Value> {
        const CHUNK: usize = 48 * 1024;
        let p = self
            .db
            .proof(k, r.proof.ok_or_else(invalid)?)?
            .ok_or_else(invalid)?;
        let side = r.side.as_deref().ok_or_else(invalid)?;
        let digest = r.digest.as_deref().ok_or_else(invalid)?;
        let generation = self.db.proof_generation()?;
        let mut files = self.files.borrow_mut();
        let hit = files.iter().position(|f| {
            f.proof == p.id && f.side == side && f.digest == digest && f.generation == generation
        });
        let cached = hit.and_then(|i| files.remove(i));
        let verified = cached.is_some();
        let data = match cached {
            Some(file) => file.data,
            None => match self.db.proof_file(p.id, side, digest)? {
                Some(data) => data,
                None => return Ok(state("absent")),
            },
        };
        let offset = r
            .offset
            .filter(|n| *n < data.len() && n.is_multiple_of(CHUNK))
            .ok_or_else(invalid)?;
        if !verified && checksum(&data) != digest {
            return Ok(state("corrupt"));
        }
        let end = (offset + CHUNK).min(data.len());
        let reply = json!({"version":1,"state":"ok","proof":p.id,"side":side,"offset":offset,"bytes":data.len(),
            "digest":digest,"chunk":BASE64_STANDARD.encode(&data[offset..end])});
        if data.len() <= 300 * 1024 {
            files.push_front(Verified {
                proof: p.id,
                side: side.into(),
                digest: digest.into(),
                generation,
                data,
            });
            files.truncate(8);
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(width: u32, height: u32, animated: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Eight);
            if animated {
                encoder.set_animated(1, 0).unwrap();
            }
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&vec![0; (width * height) as usize])
                .unwrap();
        }
        bytes
    }

    #[test]
    fn only_complete_single_frame_bounded_pngs_are_accepted() {
        let good = raster(4096, 1, false);
        assert_eq!(decode(&BASE64_STANDARD.encode(&good)).unwrap(), good);
        for bad in [
            b"demo".to_vec(),
            good[..good.len() / 2].to_vec(),
            raster(4097, 1, false),
            raster(1, 4097, false),
            raster(1, 1, true),
            vec![0; 300 * 1024 + 1],
        ] {
            assert!(decode(&BASE64_STANDARD.encode(bad)).is_err());
        }
    }
}
