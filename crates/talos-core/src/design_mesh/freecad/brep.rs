use std::str::{FromStr, Lines};

use super::super::geom::{invert_rigid_or_affine, mul, Mat4, IDENTITY};
use super::super::{MAX_TRIANGLES, MAX_VERTICES};

const MAX_LOCS: usize = 65_536;
const MAX_TSHAPES: usize = 200_000;
const MAX_DEPTH: usize = 64;
const MAX_VISITS: usize = 100_000;

pub(super) type Triangulation = (Vec<[f64; 3]>, Vec<[u32; 3]>);
pub(super) type FaceInstance = (usize, usize, Mat4, bool);

#[derive(Default)]
pub(super) struct BrepShape {
    pub triangulations: Vec<Triangulation>,
    pub faces: Vec<FaceInstance>,
    pub face_count: usize,
    pub fallback_used: bool,
}

enum RawLoc {
    Mat(Mat4),
    Comp(Vec<(usize, i32)>),
}

type TShape = (Option<usize>, usize, bool, Vec<(usize, usize, bool)>);
type WalkState = (Vec<usize>, usize, usize, Vec<FaceInstance>);

struct Tok<'a>(Lines<'a>, Vec<&'a str>, usize);

impl<'a> Tok<'a> {
    fn new(text: &'a str) -> Self {
        Self(text.lines(), Vec::new(), 0)
    }
    fn refill(&mut self) {
        while self.2 >= self.1.len() {
            let Some(line) = self.0.next() else { return };
            let toks: Vec<&'a str> = line.split_ascii_whitespace().collect();
            if !toks.is_empty() {
                (self.1, self.2) = (toks, 0);
            }
        }
    }
    fn next(&mut self) -> Option<&'a str> {
        self.refill();
        let t = *self.1.get(self.2)?;
        self.2 += 1;
        Some(t)
    }
    fn get<T: FromStr>(&mut self, w: &str) -> Result<T, String> {
        self.next()
            .ok_or_else(|| format!("truncated {w}"))?
            .parse()
            .map_err(|_| format!("bad {w}"))
    }
    fn f64(&mut self, w: &str) -> Result<f64, String> {
        let v: f64 = self.get(w)?;
        v.is_finite()
            .then_some(v)
            .ok_or_else(|| format!("non-finite {w}"))
    }
    fn seek(&mut self, key: &str) -> bool {
        while {
            self.refill();
            self.2 < self.1.len()
        } {
            if self.1[self.2] == key {
                self.2 += 1;
                return true;
            }
            self.2 = self.1.len();
        }
        false
    }
}

pub(super) fn parse_brep(text: &str) -> Result<BrepShape, String> {
    let v3 = text.lines().take(16).any(|l| l.contains("Topology V3"));
    let mut tok = Tok::new(text);
    if !tok.seek("Locations") {
        return Ok(BrepShape::default());
    }
    let lc: usize = tok.get("Locations")?;
    if lc > MAX_LOCS {
        return Err("BRep Locations limit".into());
    }
    let locs = {
        let raw = parse_locs(&mut tok, lc)?;
        let (mut out, mut vis) = (vec![None; raw.len()], vec![false; raw.len()]);
        (0..raw.len())
            .map(|i| res_one(i, &raw, &mut out, &mut vis, 0))
            .collect::<Result<Vec<_>, _>>()?
    };
    if !tok.seek("Triangulations") {
        return Ok(BrepShape::default());
    }
    let tc: usize = tok.get("Triangulations")?;
    if tc > MAX_LOCS {
        return Err("BRep Triangulations limit".into());
    }
    let triangulations = parse_tris(&mut tok, tc, v3)?;
    let (mut faces, mut face_count, mut fallback_used, mut root_mat) =
        (Vec::new(), 0, false, IDENTITY);
    if tok.seek("TShapes") {
        let sc: usize = tok.get("TShapes")?;
        if sc > MAX_TSHAPES {
            return Err("BRep TShapes limit".into());
        }
        let shapes = parse_shapes(&mut tok, sc, triangulations.len())?;
        if let Some(r) = tok.next() {
            let (id, rev) = shape_ref(r)?;
            let loc: usize = tok.get("root loc")?;
            if id == 0 || id > sc || loc > locs.len() {
                return Err("BRep root range".into());
            }
            root_mat = loc_mat(&locs, loc)?;
            let mut st = (Vec::new(), 0, 0, Vec::new());
            walk(&shapes, &locs, (id, root_mat, rev), &mut st)?;
            (face_count, faces) = (st.2, st.3);
        }
    }
    if faces.is_empty() && !triangulations.is_empty() {
        face_count = triangulations.len();
        faces = (1..=face_count)
            .enumerate()
            .map(|(i, tri)| (i, tri, root_mat, false))
            .collect();
        fallback_used = true;
    }
    Ok(BrepShape {
        triangulations,
        faces,
        face_count,
        fallback_used,
    })
}

fn parse_locs(tok: &mut Tok<'_>, count: usize) -> Result<Vec<RawLoc>, String> {
    let mut raw = Vec::with_capacity(count);
    for _ in 0..count {
        match tok.get::<usize>("loc type")? {
            1 => {
                let mut m = IDENTITY;
                for i in 0..12 {
                    m[i / 4][i % 4] = tok.f64("loc")?;
                }
                raw.push(RawLoc::Mat(m));
            }
            2 => {
                let mut terms = Vec::new();
                while let idx @ 1.. = tok.get::<usize>("loc ref")? {
                    let pow: i32 = tok.get("loc pow")?;
                    if idx > count || pow.unsigned_abs() > 64 || terms.len() >= 1024 {
                        return Err("BRep type-2 loc bounds".into());
                    }
                    terms.push((idx, pow));
                }
                raw.push(RawLoc::Comp(terms));
            }
            k => return Err(format!("bad loc type {k}")),
        }
    }
    Ok(raw)
}

fn res_one(
    i: usize,
    raw: &[RawLoc],
    out: &mut [Option<Mat4>],
    vis: &mut [bool],
    d: usize,
) -> Result<Mat4, String> {
    if let Some(m) = out[i] {
        return Ok(m);
    }
    if d > MAX_DEPTH || vis[i] {
        return Err("cyclic BRep loc".into());
    }
    vis[i] = true;
    let mat = match &raw[i] {
        RawLoc::Mat(m) => *m,
        RawLoc::Comp(terms) => {
            let mut acc = IDENTITY;
            for &(t, p) in terms {
                let base = res_one(t - 1, raw, out, vis, d + 1)?;
                let step = if p >= 0 {
                    base
                } else {
                    invert_rigid_or_affine(base).ok_or("singular loc")?
                };
                for _ in 0..p.unsigned_abs() {
                    acc = mul(acc, step);
                }
            }
            acc
        }
    };
    vis[i] = false;
    if mat.iter().flatten().any(|v| !v.is_finite()) {
        return Err("non-finite loc".into());
    }
    out[i] = Some(mat);
    Ok(mat)
}

fn loc_mat(locs: &[Mat4], idx: usize) -> Result<Mat4, String> {
    if idx == 0 {
        return Ok(IDENTITY);
    }
    locs.get(idx - 1)
        .copied()
        .ok_or_else(|| "BRep loc range".into())
}

fn parse_tris(tok: &mut Tok<'_>, count: usize, v3: bool) -> Result<Vec<Triangulation>, String> {
    let (mut out, mut tv, mut tt) = (Vec::with_capacity(count), 0usize, 0usize);
    for _ in 0..count {
        tok.refill();
        let rem = tok.1.len().saturating_sub(tok.2);
        let (nv, nt): (usize, usize) = (tok.get("nodes")?, tok.get("tris")?);
        let uv: i32 = tok.get("uv")?;
        let nm: i32 = if v3 || rem >= 5 {
            tok.get("normals")?
        } else {
            0
        };
        tok.f64("deflection")?;
        tv = tv
            .checked_add(nv)
            .filter(|&v| v <= MAX_VERTICES)
            .ok_or("BRep vertex limit")?;
        tt = tt
            .checked_add(nt)
            .filter(|&t| t <= MAX_TRIANGLES)
            .ok_or("BRep tri limit")?;
        let mut vs = Vec::with_capacity(nv);
        for _ in 0..nv {
            let p = [tok.f64("vx")?, tok.f64("vy")?, tok.f64("vz")?];
            if p.iter().any(|&v| !(v as f32).is_finite()) {
                return Err("BRep vertex overflow".into());
            }
            vs.push(p);
        }
        for _ in 0..usize::from(uv != 0) * nv * 2 {
            tok.f64("uv")?;
        }
        let mut ts = Vec::with_capacity(nt);
        for _ in 0..nt {
            let t: [usize; 3] = [tok.get("ta")?, tok.get("tb")?, tok.get("tc")?];
            if t.iter().any(|&i| i == 0 || i > nv) {
                return Err("BRep tri range".into());
            }
            ts.push(t.map(|i| (i - 1) as u32));
        }
        for _ in 0..usize::from(nm != 0) * nv * 3 {
            tok.f64("normal")?;
        }
        out.push((vs, ts));
    }
    Ok(out)
}

fn parse_shapes(tok: &mut Tok<'_>, count: usize, tri_c: usize) -> Result<Vec<TShape>, String> {
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let face = tok.next().ok_or("truncated TShape")? == "Fa";
        let (mut tri, mut loc) = (None, 0usize);
        if face {
            let _ = (
                tok.get::<i32>("nat")?,
                tok.f64("tol")?,
                tok.get::<usize>("surf")?,
            );
            loc = tok.get("face loc")?;
        }
        loop {
            let f = tok.next().ok_or("truncated flags")?;
            if f.len() == 7 && f.bytes().all(|b| b == b'0' || b == b'1') {
                break;
            }
            if face && f == "2" {
                let idx: usize = tok.get("face tri")?;
                if idx >= 1 && idx <= tri_c && tri.is_none() {
                    tri = Some(idx);
                }
            }
        }
        let mut kids = Vec::new();
        while let Some(r) = tok.next() {
            if r == "*" {
                break;
            }
            let (id, rev) = shape_ref(r)?;
            let cloc: usize = tok.get("kid loc")?;
            if id >= 1 && id <= count {
                kids.push((id, cloc, rev));
            }
        }
        out.push((tri, loc, face, kids));
    }
    Ok(out)
}

fn shape_ref(tok: &str) -> Result<(usize, bool), String> {
    let (rev, s) = tok.strip_prefix('-').map_or_else(
        || (false, tok.strip_prefix(['+', 'i', 'e']).unwrap_or(tok)),
        |r| (true, r),
    );
    Ok((s.parse().map_err(|_| format!("bad ref '{tok}'"))?, rev))
}

fn walk(
    shapes: &[TShape],
    locs: &[Mat4],
    cur: (usize, Mat4, bool),
    st: &mut WalkState,
) -> Result<(), String> {
    let (id, mat, rev) = cur;
    if st.0.len() >= MAX_DEPTH || st.0.contains(&id) {
        return Err("cyclic TShape".into());
    }
    st.1 += 1;
    if st.1 > MAX_VISITS {
        return Err("BRep traversal limit".into());
    }
    let sh = &shapes[shapes.len().checked_sub(id).ok_or("bad TShape id")?];
    if sh.2 {
        let ord = st.2;
        st.2 += 1;
        if let Some(tri) = sh.0 {
            st.3.push((ord, tri, mul(mat, loc_mat(locs, sh.1)?), rev));
        }
        return Ok(());
    }
    st.0.push(id);
    for &(kid, kl, kr) in &sh.3 {
        walk(
            shapes,
            locs,
            (kid, mul(mat, loc_mat(locs, kl)?), rev ^ kr),
            st,
        )?;
    }
    st.0.pop();
    Ok(())
}
