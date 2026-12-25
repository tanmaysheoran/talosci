use crate::formats::container::zip::Archive;
use crate::formats::input::{Budget, Bytes, Parse};
use serde_json::Value;

use super::archive::stop_message;
use super::ogs_world::{
    check_identity, check_root_instance, check_version, expect, identifier, tag, tag_bytes, tags,
    unsupported,
};

pub(super) fn check_assembly_world(world: &[u8]) -> Parse<()> {
    check_version(world, true)?;
    let mut instances = tags(world, "Instance").map(|end| end - tag_bytes("Instance").len());
    let occurrence = instances.next().ok_or_else(unsupported)?;
    let root = instances.next().ok_or_else(unsupported)?;
    if instances.next().is_some() {
        return Err(unsupported());
    }
    let context = tags(&world[..occurrence], "EIPContextsClientType")
        .last()
        .ok_or_else(unsupported)?;
    let mut groups = tags(&world[context..occurrence], "GroupNode");
    let group = context + groups.next().ok_or_else(unsupported)?;
    if groups.next().is_some() {
        return Err(unsupported());
    }
    let mut input = Bytes::little(&world[..occurrence]).at(group);
    let id = identifier(&mut input, true)?;
    expect(&mut input, &[0, 0, 0, 0, 1, 0])?;
    for word in [4u32, 7, 3, 16, 0, 0, 1] {
        expect(&mut input, &word.to_le_bytes())?;
    }
    tag(&mut input, "TransformAttribute")?;
    check_identity(&mut input)?;
    if identifier(&mut input, true)? != id {
        return Err(unsupported());
    }
    expect(
        &mut input,
        &[
            1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0,
        ],
    )?;
    tag(&mut input, "VisibilityAttribute")?;
    expect(&mut input, &[0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 2, 1])?;
    input.skip(23)?;
    expect(&mut input, &[1])?;
    if input.remaining() != 0 || tags(&world[occurrence..root], "TransformAttribute").count() != 1 {
        return Err(unsupported());
    }
    check_root_instance(world, root, true)
}

pub(super) fn check_package(
    bytes: &[u8],
    budget: &mut Budget,
    root: &str,
    part: &str,
) -> Result<(), String> {
    let archive = Archive::open(bytes, budget).map_err(stop_message)?;
    let load = |name, budget: &mut Budget| {
        let member = archive
            .files()
            .find(|member| member.name == name && member.size <= 256 * 1024)
            .ok_or_else(|| format!("missing or oversized Fusion package {name}"))?;
        let bytes = archive.read(member, budget).map_err(stop_message)?;
        serde_json::from_slice::<Value>(&bytes)
            .map_err(|_| format!("invalid Fusion package {name}"))
    };
    let manifest = load("Manifest.json", budget)?;
    let description = load("DesignDescription.json", budget)?;
    let graph = &description["designDescription"]["designGraphs"];
    let supported = || {
        let [graph] = graph.as_array()?.as_slice() else {
            return None;
        };
        let [root_id] = graph["rootIds"].as_array()?.as_slice() else {
            return None;
        };
        let objects = graph["designObjects"].as_array()?;
        if objects.len() != 2
            || archive
                .files()
                .filter(|m| m.name.to_ascii_lowercase().ends_with(".f3d"))
                .count()
                != 2
        {
            return None;
        }
        let root_obj = objects.iter().find(|obj| obj["relativePath"] == root)?;
        let part_obj = objects.iter().find(|obj| obj["relativePath"] == part)?;
        let [reference] = root_obj["references"].as_array()?.as_slice() else {
            return None;
        };
        let [ref_id] = reference["ids"].as_array()?.as_slice() else {
            return None;
        };
        Some(
            manifest["root"] == root
                && root_obj["id"] == *root_id
                && root_id.is_u64()
                && part_obj["id"] == *ref_id
                && ref_id.is_u64()
                && ref_id != root_id
                && reference["type"] == "XREF"
                && part_obj["references"].as_array()?.is_empty(),
        )
    };
    if supported() == Some(true) {
        Ok(())
    } else {
        Err("unsupported Fusion package reference graph".into())
    }
}
