use super::*;

/// Rewrite a binary STL into canonical order + canonical rotation + predictor-1 normals + zero attributes
/// (`talos mesh canonicalize`, MESH_CODEC_PLAN.md §10.2 & §10.5).
pub fn canonicalize_stl_bytes(input_bytes: &[u8]) -> Result<Vec<u8>> {
    let stl = parse_binary_stl(input_bytes)?;
    let sorted = canonicalize_and_sort(&stl);

    let mut header = [0u8; STL_HEADER_LEN];
    let tag = b"talos-canonical-v1";
    header[..tag.len()].copy_from_slice(tag);

    let normals: Vec<[u32; 3]> = sorted
        .par_iter()
        .map(|t| predict_cross_f32(t.verts))
        .collect();
    let vertices: Vec<[[u32; 3]; 3]> = sorted.iter().map(|t| t.verts).collect();
    let attrs = vec![0u16; sorted.len()];

    let canon_stl = BinaryStl {
        header,
        declared_count: sorted.len() as u32,
        normals,
        vertices,
        attrs,
        trailer: Vec::new(),
    };
    Ok(canon_stl.to_bytes())
}

/// Helper to generate a clean watertight 2-element motorsport rear wing STL (closed mainplane
/// + independently adjustable closed flap), used for tests, fixtures, benchmarks, and Phase 1 exit criteria.
pub fn generate_parametric_wing_stl(
    span_mm: f32,
    chord_mm: f32,
    flap_aoa_deg: f32,
    span_segs: usize,
    chord_segs: usize,
    canonical: bool,
) -> Vec<u8> {
    let ny = span_segs.max(2);
    let y0 = -0.5 * span_mm;
    let dy = span_mm / (ny as f32);

    let mut tris: Vec<([f32; 3], [[f32; 3]; 3], u16)> = Vec::new();

    let mut push_extruded_element = |ring: &[[f32; 2]]| {
        let m = ring.len();
        for iy in 0..ny {
            let ya = y0 + (iy as f32) * dy;
            let yb = y0 + ((iy + 1) as f32) * dy;
            for ip in 0..m {
                let ip_next = (ip + 1) % m;
                let a0 = [ring[ip][0], ya, ring[ip][1]];
                let a1 = [ring[ip_next][0], ya, ring[ip_next][1]];
                let b0 = [ring[ip][0], yb, ring[ip][1]];
                let b1 = [ring[ip_next][0], yb, ring[ip_next][1]];

                for tri in [[a0, b0, a1], [a1, b0, b1]] {
                    let raw_v = [
                        [
                            tri[0][0].to_bits(),
                            tri[0][1].to_bits(),
                            tri[0][2].to_bits(),
                        ],
                        [
                            tri[1][0].to_bits(),
                            tri[1][1].to_bits(),
                            tri[1][2].to_bits(),
                        ],
                        [
                            tri[2][0].to_bits(),
                            tri[2][1].to_bits(),
                            tri[2][2].to_bits(),
                        ],
                    ];
                    let n = predict_cross_f32(raw_v);
                    tris.push((
                        [
                            f32::from_bits(n[0]),
                            f32::from_bits(n[1]),
                            f32::from_bits(n[2]),
                        ],
                        tri,
                        0,
                    ));
                }
            }
        }
        let cx: f32 = ring.iter().map(|p| p[0]).sum::<f32>() / (m as f32);
        let cz: f32 = ring.iter().map(|p| p[1]).sum::<f32>() / (m as f32);
        let cap_left = [cx, y0, cz];
        let cap_right = [cx, y0 + span_mm, cz];
        for ip in 0..m {
            let ip_next = (ip + 1) % m;
            let l0 = [ring[ip][0], y0, ring[ip][1]];
            let l1 = [ring[ip_next][0], y0, ring[ip_next][1]];
            let r0 = [ring[ip][0], y0 + span_mm, ring[ip][1]];
            let r1 = [ring[ip_next][0], y0 + span_mm, ring[ip_next][1]];
            for tri in [[cap_left, l0, l1], [cap_right, r1, r0]] {
                let raw_v = [
                    [
                        tri[0][0].to_bits(),
                        tri[0][1].to_bits(),
                        tri[0][2].to_bits(),
                    ],
                    [
                        tri[1][0].to_bits(),
                        tri[1][1].to_bits(),
                        tri[1][2].to_bits(),
                    ],
                    [
                        tri[2][0].to_bits(),
                        tri[2][1].to_bits(),
                        tri[2][2].to_bits(),
                    ],
                ];
                let n = predict_cross_f32(raw_v);
                tris.push((
                    [
                        f32::from_bits(n[0]),
                        f32::from_bits(n[1]),
                        f32::from_bits(n[2]),
                    ],
                    tri,
                    0,
                ));
            }
        }
    };

    let build_airfoil =
        |c_len: f32, x_off: f32, z_off: f32, aoa_deg: f32, s: usize| -> Vec<[f32; 2]> {
            let mut pts = Vec::with_capacity(2 * s);
            let aoa_rad = aoa_deg.to_radians();
            let cos_a = aoa_rad.cos();
            let sin_a = aoa_rad.sin();

            let sample = |xf: f32, upper: bool| -> [f32; 2] {
                let t = 0.12f32;
                let yt = 5.0
                    * t
                    * (0.2969 * xf.sqrt() - 0.1260 * xf - 0.3516 * xf.powi(2)
                        + 0.2843 * xf.powi(3)
                        - 0.1036 * xf.powi(4));
                let yc = 0.04 * (4.0 * xf * (1.0 - xf));
                let lx = xf * c_len;
                let lz = if upper {
                    (yc + yt) * c_len
                } else {
                    (yc - yt) * c_len
                };
                let rx = lx * cos_a - lz * sin_a;
                let rz = lx * sin_a + lz * cos_a;
                [x_off + rx, z_off + rz]
            };

            for i in 0..s {
                let theta = std::f32::consts::PI * (i as f32) / (s as f32);
                let xf = 0.5 * (1.0 - theta.cos());
                pts.push(sample(xf, true));
            }
            for i in 0..s {
                let theta = std::f32::consts::PI * (i as f32) / (s as f32);
                let xf = 0.5 * (1.0 + theta.cos());
                pts.push(sample(xf, false));
            }
            pts
        };

    let main_ring = build_airfoil(chord_mm * 0.72, 10.0, 250.0, 4.0, chord_segs.max(4));
    push_extruded_element(&main_ring);

    let flap_ring = build_airfoil(
        chord_mm * 0.36,
        10.0 + chord_mm * 0.68,
        335.0,
        flap_aoa_deg,
        (chord_segs / 2).max(4),
    );
    push_extruded_element(&flap_ring);

    let raw = stl::build_binary_stl_from_tris("talos-parametric-wing", &tris, &[]);
    if canonical {
        canonicalize_stl_bytes(&raw).expect("canonicalize generated wing")
    } else {
        raw
    }
}
