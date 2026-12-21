use super::*;

pub(super) fn validate_incidence(
    owner: &Words,
    neighbour: &Words,
    n_faces: usize,
    internal: usize,
    declared: Option<usize>,
    need_degrees: bool,
) -> Result<(Vec<u32>, usize)> {
    if owner.len() != n_faces
        || internal > n_faces
        || (neighbour.len() != internal && neighbour.len() != n_faces)
    {
        return Err(bad(format!("list counts disagree with mesh: faces={n_faces}, internal={internal}, owner={}, neighbour={}", owner.len(), neighbour.len())));
    }
    let cell_count = declared.unwrap_or_else(|| {
        (0..n_faces)
            .map(|face| owner.at(face))
            .chain((0..internal).map(|face| neighbour.at(face)))
            .max()
            .map_or(0, |max| max as usize + 1)
    });
    if cell_count > n_faces + internal {
        return Err(bad("cell count exceeds the number of face endpoints"));
    }
    let mut degree = if need_degrees {
        vec![0_u32; cell_count]
    } else {
        Vec::new()
    };
    let mut seen = (!need_degrees).then(|| Bits::new(cell_count));
    let mut observed = 0;
    let mut register = |cell| {
        if let Some(seen) = &mut seen {
            observed += usize::from(!seen.insert(cell));
        } else {
            degree[cell] += 1;
        }
    };
    for face in 0..n_faces {
        let own = owner.at(face) as usize;
        if own >= cell_count {
            return Err(bad(format!("face {face}: invalid owner {own}")));
        }
        register(own);
        if face < internal {
            let nei = neighbour.at(face) as usize;
            if nei >= cell_count || own == nei {
                return Err(bad(format!(
                    "face {face}: invalid neighbour {nei} for owner {own}"
                )));
            }
            register(nei);
        } else if neighbour.len() == n_faces && neighbour.at(face) != NONE {
            return Err(bad(format!(
                "face {face}: padded boundary neighbour must be -1"
            )));
        }
    }
    if if need_degrees {
        degree.contains(&0)
    } else {
        observed != cell_count
    } {
        return Err(bad(
            "cell labels are not dense or disagree with the declared cell count",
        ));
    }
    Ok((degree, cell_count))
}
