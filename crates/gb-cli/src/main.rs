use anyhow::Result;
fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let recipe = gb_core::Recipe::load(std::path::Path::new(&args[0]))?;
    let a = gb_rig::assemble(&recipe, &Default::default())?;
    let doc = gb_gltf::Document {
        scene_name: a.name.clone(),
        joints: a.bones.iter().map(|b| gb_gltf::Joint { name: b.name.clone(), parent: b.parent, rest: b.rest }).collect(),
        meshes: vec![gb_gltf::MeshData { name: a.name.clone(), positions: a.positions.clone(), normals: a.normals.clone(), colors: Some(a.colors.clone()),
            joints: a.skin_index.clone(), weights: a.skin_weight.clone(), indices: a.indices.clone(), ..Default::default() }],
        material: gb_gltf::Material::Clay { name: "Globberator Clay".into(), roughness: 0.85 },
        animations: vec![], scene_extras: None,
    };
    std::fs::write(&args[1], doc.to_glb()?)?;
    println!("{}", a.report);
    Ok(())
}
